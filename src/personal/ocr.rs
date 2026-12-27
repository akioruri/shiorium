//! Offline by default. OCR runs on the same passive page raster as the preview.
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use image::{Rgb, RgbImage};
use rapidocr_core::{OcrRuntime, TokioRapidOcr, model::PPOCRV6_SMALL};
use std::path::Path;
use std::{path::PathBuf, sync::Arc, time::Duration};
use tokio::sync::{Mutex, OnceCell};

static LOCAL: OnceCell<TokioRapidOcr> = OnceCell::const_new();
static QUEUE: Mutex<()> = Mutex::const_new(());

fn paths() -> (PathBuf, PathBuf) {
    let dir = env::var_os("SHIORIUM_OCR_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| "data/ocr".into());
    let library = env::var_os("SHIORIUM_ORT_LIB")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            dir.join(format!(
                "{}onnxruntime{}",
                env::consts::DLL_PREFIX,
                env::consts::DLL_SUFFIX
            ))
        });
    (dir, library)
}

pub(super) fn installed() -> bool {
    let (dir, lib) = paths();
    lib.is_file()
        && [
            "PP-OCRv6_det_small.onnx",
            "PP-OCRv6_rec_small.onnx",
            "ch_ppocr_mobile_v2.0_cls_mobile.onnx",
            "ppocrv6_dict.txt",
        ]
        .iter()
        .all(|name| dir.join(name).is_file())
}

async fn local(bytes: &[u8]) -> Result<(String, f32)> {
    let _slot = QUEUE.lock().await;
    let ocr = LOCAL
        .get_or_try_init(|| async {
            let (dir, lib) = paths();
            let runtime = tokio::task::spawn_blocking(move || OcrRuntime::load_from(lib)).await??;
            let mut config = PPOCRV6_SMALL.config(dir);
            config.inference.intra_threads = 2;
            Ok::<_, anyhow::Error>(TokioRapidOcr::new_with_runtime(config, runtime).await?)
        })
        .await?;
    let bytes = bytes.to_vec();
    let image = tokio::task::spawn_blocking(move || {
        image::load_from_memory(&bytes).map(|img| img.into_rgb8())
    })
    .await??;
    let lines = ocr
        .run_image_with_timeout(Arc::new(image), Duration::from_secs(45))
        .await?
        .output
        .lines;
    let mean = lines.iter().map(|l| l.score).sum::<f32>() / lines.len().max(1) as f32;
    Ok((
        lines
            .into_iter()
            .map(|l| l.text)
            .collect::<Vec<_>>()
            .join("\n"),
        mean,
    ))
}

// Render a fixed "OCR 2026" probe. Tests never include user documents.
fn sample() -> Result<Vec<u8>> {
    let mut img = RgbImage::from_pixel(480, 132, Rgb([255; 3]));
    let digits = [
        [14, 17, 17, 17, 17, 17, 14],
        [15, 16, 16, 16, 16, 16, 15],
        [30, 17, 17, 30, 20, 18, 17],
        [0; 7],
        [14, 17, 1, 2, 4, 8, 31],
        [14, 17, 17, 17, 17, 17, 14],
        [14, 17, 1, 2, 4, 8, 31],
        [14, 16, 16, 30, 17, 17, 14],
    ];
    for (i, digit) in digits.iter().enumerate() {
        for y in 0..70 {
            for x in 0..40 {
                if digit[y / 10] & (16 >> (x / 8)) != 0 {
                    img.put_pixel((36 + 52 * i + x) as u32, (30 + y) as u32, Rgb([18; 3]));
                }
            }
        }
    }
    let mut jpeg = vec![];
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 94).encode_image(&img)?;
    Ok(jpeg)
}

pub(super) async fn probe_local() -> Result<String> {
    let (text, _) = local(&sample()?)
        .await
        .context("input: RapidOCR 启动失败，请检查模型、字典与 ONNX Runtime")?;
    ensure!(
        text.contains("2026"),
        "input: 未能正确识别测试图，请检查本机 ONNX Runtime 版本"
    );
    Ok(text)
}

fn parse_response(engine: &str, data: &Value) -> Result<String> {
    let invalid = "input: 识别服务返回的格式不匹配，请检查接口类型";
    let text = match engine {
        "mistral" => data["pages"][0]["markdown"]
            .as_str()
            .context(invalid)?
            .to_owned(),
        "paddle_vl" => data["result"]["layoutParsingResults"][0]["markdown"]["text"]
            .as_str()
            .context(invalid)?
            .to_owned(),
        "paddle" => data["result"]["ocrResults"][0]["prunedResult"]["rec_texts"]
            .as_array()
            .context(invalid)?
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join("\n"),
        _ => anyhow::bail!("input: 不支持的 OCR 服务"),
    };
    Ok(text.replace(['\0', '\u{000c}'], " ").trim().to_owned())
}

async fn remote(c: &Value, secret: &str, bytes: &[u8]) -> Result<String> {
    let engine = c["engine"].as_str().context("engine")?;
    let image = STANDARD.encode(bytes);
    let body = if engine == "mistral" {
        json!({"model":c["model"],"document":{"type":"image_url","image_url":format!("data:image/jpeg;base64,{image}")},"include_image_base64":false})
    } else {
        json!({"file":image,"fileType":1,"visualize":false})
    };
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(45))
        .build()?;
    let mut req = client
        .post(c["endpoint"].as_str().context("endpoint")?)
        .json(&body);
    req = match c["auth"].as_str() {
        Some("token") => req.header("Authorization", format!("token {secret}")),
        Some("none") => req,
        _ => req.bearer_auth(secret),
    };
    let mut res = req
        .send()
        .await
        .context("input: 无法连接 OCR 服务，请检查地址或网络")?;
    ensure!(
        res.status().is_success(),
        "input: OCR 服务返回 HTTP {}，请检查接口地址、密钥及配额",
        res.status().as_u16()
    );
    let mut raw = Vec::new();
    while let Some(chunk) = res.chunk().await? {
        ensure!(
            raw.len() + chunk.len() <= 16 * 1024 * 1024,
            "input: OCR 单页响应过大"
        );
        raw.extend_from_slice(&chunk);
    }
    parse_response(
        engine,
        &serde_json::from_slice(&raw).context("input: OCR 服务未返回 JSON")?,
    )
}

pub(super) async fn probe_remote(c: &Value, key: &str) -> Result<()> {
    let text = remote(c, key, &sample()?).await?;
    ensure!(
        !text.is_empty(),
        "input: 接口已响应，但没有识别出测试图中的文字"
    );
    Ok(())
}

// The caller has checked can_manage and holds the workspace lock.
pub(super) async fn configure(tx: &mut sqlx::PgConnection, kb: Uuid, v: &Value) -> Result<Value> {
    let mode = v["mode"].as_str().unwrap_or("");
    ensure!(
        matches!(mode, "native" | "auto" | "priority" | "force"),
        "input: 请选择解析策略"
    );
    let name = v["service"].as_str().filter(|s| !s.is_empty());
    ensure!(
        mode != "priority" || name.is_some(),
        "input: 请选择增强服务"
    );
    if let Some(name) = name {
        ensure!(
            mode != "native" && v["consent"] == true,
            "input: 请确认允许向所选服务发送页面图片"
        );
        let revision = commands::uuid(v, "service_revision")?;
        sqlx::query_scalar::<_,String>("SELECT name FROM service_connections WHERE name=$1 AND kind='ocr' AND revision=$2 FOR SHARE")
            .bind(name).bind(revision).fetch_optional(&mut *tx).await?.context("input: OCR 连接已变更，请重新选择")?;
    }
    let n=sqlx::query("UPDATE personal_libraries SET ocr_mode=$1,ocr_service=$2,ocr_revision=gen_random_uuid() WHERE kb=$3 AND ocr_revision=$4")
        .bind(mode).bind(name).bind(kb).bind(commands::uuid(v,"expected")?).execute(tx).await?;
    ensure!(
        n.rows_affected() == 1,
        "input: 解析策略已变更，请刷新后重试"
    );
    Ok(json!({"kb":kb}))
}

struct Plan {
    mode: String,
    service: Option<String>,
    revision: Uuid,
    user: Uuid,
    kb: Uuid,
    target: Option<(Uuid, Uuid)>,
}
impl Plan {
    // Recheck the grant on every page, including after a slow local inference.
    async fn enhance(&self, pool: &PgPool, page: &[u8]) -> Result<String> {
        let (id, expected) = self.target.unzip();
        let (config, data): (Value, Vec<u8>) = sqlx::query_as(
            "SELECT c.config,c.credential FROM service_connections c
             JOIN personal_libraries l ON l.ocr_service=c.name
             JOIN personal_access a ON a.kb_id=l.kb
             WHERE a.user_id=$1 AND l.kb=$2 AND l.ocr_revision=$3 AND c.kind='ocr'
             AND l.ocr_mode<>'native' AND c.name=$4
             AND (($5::uuid IS NULL AND a.can_upload) OR (a.can_edit AND EXISTS(
                SELECT FROM live_knowledge WHERE user_id=$1 AND kb=$2 AND id=$5 AND version=$6)))",
        )
        .bind(self.user)
        .bind(self.kb)
        .bind(self.revision)
        .bind(&self.service)
        .bind(id)
        .bind(expected)
        .fetch_optional(pool)
        .await?
        .context("input: 授权或版本已变更")?;
        let secret = connections::open(&config, data)?;
        remote(&config, &secret, page).await
    }
    async fn recognize(&self, pool: &PgPool, bytes: &[u8]) -> (String, &str, bool) {
        let mut offline = None;
        let mut fallback = false;
        if self.mode == "auto" || self.service.is_none() {
            offline = local(bytes).await.ok();
            if let Some((text, score)) = &offline
                && !text.is_empty()
                && *score >= 0.85
            {
                return (text.clone(), "RapidOCR", false);
            }
        }
        if let Some(name) = self.service.as_deref() {
            if let Ok(text) = self.enhance(pool, bytes).await
                && !text.is_empty()
            {
                return (text, name, false);
            }
            fallback = true;
            if self.mode != "auto" {
                offline = local(bytes).await.ok();
            }
        }
        match offline {
            Some((text, _)) => (text, "RapidOCR", fallback),
            None => (String::new(), "", true),
        }
    }
}

pub(super) async fn parse(
    pool: &PgPool,
    user: Uuid,
    upload: &files::Upload,
    dir: &Path,
    info: &mut Value,
    text: String,
    max_text: usize,
) -> Result<String> {
    let kb = upload.kb;
    let target = upload.id.zip(upload.expected);
    if info["view"] != "page" {
        return Ok(text);
    }
    let (mode,service,revision):(String,Option<String>,Uuid)=sqlx::query_as(
        "SELECT l.ocr_mode,l.ocr_service,l.ocr_revision FROM personal_libraries l JOIN personal_access a ON l.kb=a.kb_id WHERE a.user_id=$1 AND l.kb=$2")
        .bind(user).bind(kb).fetch_one(pool).await?;
    ensure!(
        upload.ocr_revision.is_none_or(|rev| rev == revision),
        "input: 解析策略已变更，请重新打开知识库"
    );
    if let Some((id, expected)) = target {
        let current:bool=sqlx::query_scalar("SELECT EXISTS (SELECT FROM live_knowledge WHERE id=$1 AND user_id=$2 AND kb=$3 AND version=$4)")
            .bind(id).bind(user).bind(kb).bind(expected).fetch_one(pool).await?;
        ensure!(current, "input: version conflict");
    }
    info["strategy"] = json!(mode);
    if mode == "native" {
        return Ok(text);
    }
    let plan = Plan {
        mode,
        service,
        revision,
        user,
        kb,
        target,
    };
    let mut used = text.len();
    let mut pages = text
        .split("\n\u{000c}\n")
        .map(str::to_owned)
        .collect::<Vec<_>>();
    let labels = info["pages"].as_array().context("page labels")?;
    ensure!(pages.len() == labels.len(), "inconsistent page count");
    let mut recognized = vec![];
    let mut empty = vec![];
    let mut failed = vec![];
    let mut engines = std::collections::BTreeMap::<String, usize>::new();
    let blank: Vec<usize> = serde_json::from_value(info["blank"].clone())?;
    for (i, content) in pages.iter_mut().enumerate() {
        let missing = blank.binary_search(&i).is_ok();
        if !missing && plan.mode != "force" {
            continue;
        }
        let bytes = tokio::fs::read(dir.join(i.to_string())).await?;
        let (result, engine, fallback) = plan.recognize(pool, &bytes).await;
        if fallback {
            failed.push(i);
        }
        if !result.trim().is_empty() {
            let label = labels[i].as_str().context("page label")?;
            let supplement = content
                .split_once("\n\n【原文补充】")
                .map(|(_, extra)| format!("\n\n【原文补充】{extra}"))
                .unwrap_or_default();
            used -= content.len();
            *content = format!("【{label}】\n{result}{supplement}");
            used += content.len();
            ensure!(used <= max_text, "input: 超出 OCR 文本大小限制，请拆分文件");
            recognized.push(i);
            *engines.entry(engine.to_owned()).or_default() += 1;
        } else if missing {
            empty.push(i);
        }
    }
    info["ocr"] = json!(recognized);
    info["blank"] = json!(empty);
    info["fallback"] = json!(failed);
    info["engines"] = json!(engines);
    Ok(pages.join("\n\u{000c}\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    #[ignore = "requires scripts/install-ocr.py"]
    async fn native_engine() -> Result<()> {
        assert!(probe_local().await?.contains("2026"));
        Ok(())
    }
    #[test]
    fn service_protocols() -> Result<()> {
        assert_eq!(
            parse_response("mistral", &json!({"pages":[{"markdown":"## 文档"}]}))?,
            "## 文档"
        );
        assert_eq!(
            parse_response(
                "paddle",
                &json!({"result":{"ocrResults":[{"prunedResult":{"rec_texts":["行一","行二"]}}]}})
            )?,
            "行一\n行二"
        );
        assert_eq!(
            parse_response(
                "paddle_vl",
                &json!({"result":{"layoutParsingResults":[{"markdown":{"text":"内容"}}]}})
            )?,
            "内容"
        );
        assert!(parse_response("mistral", &json!({"error":"bad key"})).is_err());
        Ok(())
    }
}
