use super::*;
use crate::{
    parser::{self, hash},
    retrieval::keywords,
};
use sqlx::{Postgres, Transaction};
type Tx<'a> = Transaction<'a, Postgres>;
pub(super) const OPS: &[(&str, &str, &str, bool)] = &[
    (
        "list_knowledge_bases",
        "List workspace and accessible libraries",
        "",
        false,
    ),
    (
        "search",
        "Search current documents and Wiki across permitted libraries",
        "query kb? kind? tag? offset?",
        false,
    ),
    (
        "fetch",
        "Read an item by UUID. Pin its version and optionally locate a search passage by ordinal.",
        "id version? passage?",
        false,
    ),
    (
        "list_topics",
        "List document tags, counts and published Wiki IDs by library. Empty tag means untagged.",
        "kb?",
        false,
    ),
    ("list_versions", "List version IDs for an item", "id", false),
    (
        "create_document",
        "Import a UTF-8 original",
        "kb title body tags? links? tag_mode?",
        true,
    ),
    (
        "create_page",
        "Publish Wiki page with original version references",
        "kb title body tags? links? sources?",
        true,
    ),
    (
        "update_document",
        "Replace original, targeting its ID and current version",
        "id expected title body tags? links? tag_mode?",
        true,
    ),
    (
        "update_page",
        "Publish new Wiki revision; retain omitted tags, links and sources",
        "id expected title body tags? links? sources?",
        true,
    ),
    (
        "delete_item",
        "Move document or page to trash",
        "id expected",
        true,
    ),
    (
        "restore_version",
        "Restore revision as a new version",
        "id expected version",
        true,
    ),
    (
        "report_conflict",
        "Flag contradictory originals in the same library",
        "kb expected version reason",
        true,
    ),
    (
        "resolve_conflict",
        "Record decision for dispute ID",
        "kb id decision",
        true,
    ),
    ("list_conflicts", "List current disputes", "kb", false),
    ("list_trash", "List restorable identifiers", "kb", false),
];
fn strval<'a>(v: &'a Value, k: &str) -> Result<&'a str> {
    v[k].as_str()
        .filter(|s| !s.trim().is_empty())
        .context("input: missing text")
}
pub(super) fn uuid(v: &Value, k: &str) -> Result<Uuid> {
    strval(v, k)?.parse().context("input: UUID required")
}
fn ids(v: &Value, k: &str) -> Result<Vec<Uuid>> {
    let ids: Vec<Uuid> =
        serde_json::from_value(v[k].clone()).context("input: invalid references")?;
    ensure!(
        ids.iter().collect::<std::collections::HashSet<_>>().len() == ids.len(),
        "input: duplicate references"
    );
    Ok(ids)
}
pub(super) async fn library(tx: &mut Tx<'_>, user: Uuid, ws: Uuid, name: &str) -> Result<Uuid> {
    let kb: Uuid = sqlx::query_scalar(
        "INSERT INTO knowledge_bases(slug,name) VALUES(gen_random_uuid()::text,$1) RETURNING id",
    )
    .bind(name)
    .fetch_one(&mut **tx)
    .await?;
    sqlx::query("INSERT INTO personal_libraries(kb,workspace) VALUES($1,$2)")
        .bind(kb)
        .bind(ws)
        .execute(&mut **tx)
        .await?;
    sqlx::query("INSERT INTO knowledge_base_permissions(user_id,kb_id,can_read,can_download,can_history,can_upload,can_edit,can_delete,can_manage) VALUES($1,$2,true,true,true,true,true,true,true)").bind(user).bind(kb).execute(&mut **tx).await?;
    Ok(kb)
}
impl App {
    pub(super) async fn execute(
        &self,
        actor: Actor,
        op: &str,
        v: Value,
        origin: &str,
    ) -> Result<Value> {
        // Do not fetch and decrypt provider credentials for ordinary reads or
        // writes. Configuration resolves the requested binding under its lock.
        if matches!(op, "search" | "advice") || (op == "list_knowledge_bases" && actor.write) {
            self.with_connections()
                .await?
                .execute_inner(actor, op, v, origin, None)
                .await
        } else {
            self.execute_inner(actor, op, v, origin, None).await
        }
    }
    pub(super) async fn execute_inner(
        &self,
        actor: Actor,
        op: &str,
        v: Value,
        origin: &str,
        asset: Option<&files::Asset>,
    ) -> Result<Value> {
        ensure!(v.is_object(), "input: object required");
        let write = match op {
            "rebuild_topic" | "synthesize" | "configure_ocr" | "configure" | "create_library"
            | "update_library" | "delete_library" | "restore_library" | "review" | "authority"
                if origin == "web" =>
            {
                true
            }
            "version_text" | "repairs" | "removed_libraries" | "tag_page" | "catalog"
            | "advice" | "tasks"
                if origin == "web" =>
            {
                false
            }
            _ => {
                OPS.iter()
                    .find(|x| x.0 == op)
                    .context("input: unknown operation")?
                    .3
            }
        };
        ensure!(!write || actor.write, "input: knowledge:write required");
        let user = actor.user;
        if op == "search" {
            return self.search(user, &v).await;
        }
        if op == "advice" {
            ensure!(actor.write, "input: knowledge:write required");
            return self.advice(user, &v).await;
        }
        if !write {
            let mut tx = self.pool.begin().await?;
            workspace(&mut tx, user).await?;
            // Historical drafts and paid conflict advice belong to the editing workflow.
            if !actor.write {
                ensure!(
                    op != "advice" && (op != "version_text" || v.get("task").is_none()),
                    "input: knowledge:write required"
                );
                if matches!(op, "repairs" | "removed_libraries" | "tasks") {
                    return Ok(json!({"results":[]}));
                }
            }
            let mut response = self.read(&mut tx, user, op, v).await?;
            if op == "list_knowledge_bases" {
                response["write"] = json!(actor.write);
                if !actor.write {
                    response["models"] = json!([]);
                    for lib in response["results"]
                        .as_array_mut()
                        .context("invalid libraries")?
                    {
                        for field in ["manage", "upload", "edit", "delete"] {
                            lib[field] = json!(false);
                        }
                        for field in ["attention", "repairs", "queued"] {
                            lib[field] = json!(0);
                        }
                        if let Some(row) = lib.as_object_mut() {
                            row.remove("generator_target");
                            row.remove("embedder_target");
                        }
                    }
                }
            }
            if op == "fetch" && origin == "web" {
                preview::attach(&mut response);
            }
            return Ok(response);
        }
        let request = uuid(&v, "request_id")?;
        let fp = if let Some(file) = asset {
            // OCR text may differ across retries. Identify the source bytes instead.
            files::upload_fingerprint(op, &v, &file.digest)
        } else {
            hash(format!("{origin}:{op}:{v}").as_bytes())
        };
        // Parsing and tokenizing are independent of the workspace write order.
        // Preflight large, complete revisions, then check the request receipt,
        // current version and all grants again inside the serialized mutation.
        let prepared = if matches!(
            op,
            "create_document" | "update_document" | "create_page" | "update_page"
        ) && let (Some(title), Some(body)) =
            (v["title"].as_str(), v["body"].as_str())
            && body.len() >= 64_000
        {
            let creating = op.starts_with("create_");
            let wiki = op.ends_with("_page");
            let target = uuid(&v, if creating { "kb" } else { "id" })?;
            let allowed:bool=sqlx::query_scalar(
              "SELECT NOT EXISTS(SELECT FROM knowledge_events WHERE actor=$1 AND request_id=$2)
                 AND EXISTS(SELECT FROM personal_access a WHERE a.user_id=$1
                   AND CASE WHEN $4 THEN a.kb_id=$3 AND (CASE WHEN $5 THEN a.can_edit ELSE a.can_upload END)
                       ELSE a.can_edit AND EXISTS(SELECT FROM items i WHERE i.id=$3 AND i.kb=a.kb_id
                                               AND NOT i.deleted AND i.current_id=$6) END)"
            ).bind(user).bind(request).bind(target).bind(creating).bind(wiki)
              .bind(if creating {None} else {Some(uuid(&v,"expected")?)})
              .fetch_one(&self.pool).await?;
            if allowed {
                Some(prepare(title, body, wiki).await?)
            } else {
                None
            }
        } else {
            None
        };
        let mut tx = self.pool.begin().await?;
        let ws = workspace(&mut tx, user).await?;
        sqlx::query("SELECT id FROM workspaces WHERE id=$1 FOR UPDATE")
            .bind(ws)
            .fetch_one(&mut *tx)
            .await?;
        let prior: Option<(String, Value)> = sqlx::query_as(
            "SELECT fingerprint,result FROM knowledge_events WHERE actor=$1 AND request_id=$2",
        )
        .bind(user)
        .bind(request)
        .fetch_optional(&mut *tx)
        .await?;
        if let Some((key, result)) = prior {
            ensure!(key == fp, "input: request ID reused");
            return Ok(result);
        }
        if let Some(file) = asset {
            let claim=sqlx::query("DELETE FROM upload_claims WHERE actor=$1 AND request_id=$2 AND fingerprint=$3 AND lease=$4")
                .bind(user).bind(request).bind(&fp).bind(file.lease).execute(&mut *tx).await?;
            ensure!(
                claim.rows_affected() == 1,
                "input: 任务已被接管，请使用原请求重试"
            );
        } else {
            let active:bool=sqlx::query_scalar("SELECT EXISTS(SELECT FROM upload_claims WHERE actor=$1 AND request_id=$2 AND lease_until>now())")
                .bind(user).bind(request).fetch_one(&mut *tx).await?;
            ensure!(!active, "input: request ID reused");
        }
        let result = if matches!(
            op,
            "create_library" | "update_library" | "delete_library" | "restore_library"
        ) {
            libraries::change(&mut tx, user, ws, op, &v).await?
        } else {
            let reference = match op {
                "restore_version" => Some(uuid(&v, "version")?),
                "update_document" => Some(uuid(&v, "expected")?),
                _ => None,
            };
            let result = self.mutate(&mut tx, user, op, v, origin, prepared).await?;
            if let Some(file) = asset {
                file.persist(&mut tx, uuid(&result, "version")?).await?;
            } else if let Some(prior) = reference {
                // A text correction does not rewrite the uploaded original.
                sqlx::query("INSERT INTO revision_files(revision,asset) SELECT $1,asset FROM revision_files WHERE revision=$2")
                    .bind(uuid(&result,"version")?).bind(prior).execute(&mut *tx).await?;
            }
            result
        };
        sqlx::query("INSERT INTO knowledge_events(actor,request_id,fingerprint,result,operation,origin) VALUES($1,$2,$3,$4,$5,$6)").bind(user).bind(request).bind(fp).bind(&result).bind(op).bind(origin).execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(result)
    }
    async fn read(&self, tx: &mut Tx<'_>, user: Uuid, op: &str, v: Value) -> Result<Value> {
        let tag = v
            .get("tag")
            .map(|x| x.as_str().map(str::trim).context("input: invalid tag"))
            .transpose()?;
        if op == "catalog" {
            ensure!(
                v.get("kind").is_none() || matches!(v["kind"].as_str(), Some("document" | "wiki")),
                "input: invalid kind"
            );
        }
        let mut results: Vec<Value> = match op {
            "list_topics" => {
                sqlx::query_scalar(include_str!("topics.sql"))
                    .bind(user)
                    .bind(v.get("kb").map(|_| uuid(&v, "kb")).transpose()?)
                    .fetch_all(&mut **tx)
                    .await?
            }
            "version_text" => {
                return sqlx::query_scalar(include_str!("version_text.sql"))
                    .bind(user)
                    .bind(uuid(&v, "id")?)
                    .bind(uuid(&v, "version")?)
                    .bind(v.get("task").map(|_| uuid(&v, "task")).transpose()?)
                    .fetch_optional(&mut **tx)
                    .await?
                    .context("input: 版本或来源已不可用，请刷新后重试");
            }
            "repairs" => {
                sqlx::query_scalar(include_str!("repairs.sql"))
                    .bind(user)
                    .bind(uuid(&v, "kb")?)
                    .bind(v.get("id").map(|_| uuid(&v, "id")).transpose()?)
                    .fetch_all(&mut **tx)
                    .await?
            }
            "removed_libraries" => libraries::removed(tx, user).await?,
            "list_knowledge_bases" => {
                sqlx::query_scalar(include_str!("libraries.sql"))
                    .bind(user)
                    .fetch_all(&mut **tx)
                    .await?
            }
            "tag_page" => {
                let id:Option<Uuid>=sqlx::query_scalar("SELECT l.id FROM live_knowledge l JOIN items i ON i.id=l.id WHERE l.kb=$1 AND l.user_id=$2 AND i.wiki_tag=lower($3)").bind(uuid(&v,"kb")?).bind(user).bind(strval(&v,"tag")?).fetch_optional(&mut **tx).await?;
                return Ok(json!({"id":id}));
            }
            "catalog" => {
                let kb = v.get("kb").map(|_| uuid(&v, "kb")).transpose()?;
                sqlx::query_scalar(include_str!("catalog.sql"))
                    .bind(user)
                    .bind(kb)
                    .bind(v["kind"].as_str())
                    .bind(v["sort"].as_str())
                    .bind(v["offset"].as_i64().unwrap_or(0).max(0))
                    .bind(tag)
                    .fetch_all(&mut **tx)
                    .await?
            }
            "fetch" => {
                let id = uuid(&v, "id")?;
                let mut row: Value = sqlx::query_scalar(include_str!("fetch.sql"))
                    .bind(user)
                    .bind(id)
                    .bind(v.get("version").map(|_| uuid(&v, "version")).transpose()?)
                    .fetch_optional(&mut **tx)
                    .await?
                    .context("input: unavailable or stale")?;
                if let Some(file)=sqlx::query_scalar::<_,Value>("SELECT info || jsonb_build_object('name',name,'bytes',bytes,'download',can_download) FROM live_files WHERE version=$1 AND user_id=$2")
 .bind(uuid(&row,"version")?).bind(user).fetch_optional(&mut **tx).await? {
    row["file"]=file;
 }
                search::locate(tx, &mut row, &v).await?;
                row["url"] = json!(search::url(&self.cfg.origin, &row));
                return Ok(row);
            }
            "list_versions" | "list_trash" => {
                let trash = op == "list_trash";
                sqlx::query_scalar(include_str!("versions.sql"))
                    .bind(user)
                    .bind(uuid(&v, if trash { "kb" } else { "id" })?)
                    .bind(trash)
                    .fetch_all(&mut **tx)
                    .await?
            }
            "list_conflicts" => {
                sqlx::query_scalar(include_str!("conflicts.sql"))
                    .bind(user)
                    .bind(uuid(&v, "kb")?)
                    .fetch_all(&mut **tx)
                    .await?
            }
            "tasks" => {
                sqlx::query_scalar(include_str!("tasks.sql"))
                    .bind(user)
                    .bind(uuid(&v, "kb")?)
                    .bind(v["include_queued"] == true)
                    .fetch_all(&mut **tx)
                    .await?
            }
            _ => anyhow::bail!("input: unknown read"),
        };
        let paged = op == "catalog";
        let has_more = paged && results.len() > 100;
        if has_more {
            results.truncate(100);
        }
        if op == "catalog" {
            for r in &mut results {
                search::annotate(r);
            }
        }
        if op == "list_knowledge_bases" {
            return Ok(
                json!({"results":results,"models":self.models.iter().map(|(name,m)|json!({"name":name,"kind":m.kind,"endpoint":m.base_url,"model":m.model,"target":m.target()})).collect::<Vec<_>>()}),
            );
        }
        if paged {
            return Ok(json!({"results":results,"has_more":has_more}));
        }
        Ok(json!({"results":results}))
    }
    async fn mutate(
        &self,
        tx: &mut Tx<'_>,
        user: Uuid,
        op: &str,
        mut v: Value,
        origin: &str,
        prepared: Option<Prepared>,
    ) -> Result<Value> {
        let create = matches!(op, "create_document" | "create_page");
        let mut current = None;
        let mut wiki_tag = None;
        let mut item = Uuid::new_v4();
        let mut wiki = op == "create_page";
        let kb = if matches!(
            op,
            "delete_item" | "restore_version" | "update_document" | "update_page"
        ) {
            item = uuid(&v, "id")?;
            let (kb,kind,ver,deleted,key):(Uuid,String,Uuid,bool,Option<String>)=sqlx::query_as("SELECT i.kb,i.kind,current_id,deleted,i.wiki_tag FROM items i JOIN personal_access a ON a.kb_id=i.kb WHERE i.id=$1 AND user_id=$2 FOR UPDATE OF i").bind(item).bind(user).fetch_one(&mut **tx).await?;
            ensure!(ver == uuid(&v, "expected")?, "input: version conflict");
            ensure!(!deleted || op == "restore_version", "input: deleted");
            current = Some(ver);
            wiki_tag = key;
            wiki = kind == "wiki";
            ensure!(
                !op.starts_with("update") || wiki == (op == "update_page"),
                "input: wrong kind"
            );
            kb
        } else {
            uuid(&v, "kb")?
        };
        let access: Value = sqlx::query_scalar(
            "SELECT to_jsonb(a)||jsonb_build_object('settings_revision',l.settings_revision,
                  'generator_target',l.generator_target,'embedder_target',l.embedder_target,'ocr_revision',l.ocr_revision)
             FROM personal_access a JOIN personal_libraries l ON l.kb=a.kb_id WHERE kb_id=$1 AND user_id=$2",
        )
        .bind(kb)
        .bind(user)
        .fetch_optional(&mut **tx)
        .await?
        .context("input: permission denied")?;
        let grant = match op {
            "rebuild_topic" | "configure_ocr" | "configure" | "resolve_conflict" | "review"
            | "authority" => "can_manage",
            "delete_item" => "can_delete",
            "create_document" => "can_upload",
            _ => "can_edit",
        };
        ensure!(access[grant] == true, "input: permission denied");
        if !v["ocr_revision"].is_null() {
            ensure!(
                v["ocr_revision"] == access["ocr_revision"],
                "input: 解析策略已变更，请刷新后重试"
            );
        }
        if op == "configure" || v.get("settings_revision").is_some() {
            let field = if op == "configure" {
                "expected"
            } else {
                "settings_revision"
            };
            ensure!(
                v[field] == access["settings_revision"],
                "input: 知识库设置已更改，请保留当前修改，重新打开设置核对后再提交"
            );
        }
        match op {
            "rebuild_topic" => {
                let label = strval(&v, "tag")?.trim();
                let key: String = sqlx::query_scalar("SELECT lower($1)")
                    .bind(label)
                    .fetch_one(&mut **tx)
                    .await?;
                let active:bool=sqlx::query_scalar("SELECT EXISTS(SELECT FROM available_tasks WHERE kb=$1 AND tag_key=$2 AND state IN ('queued','review','failed'))").bind(kb).bind(&key).fetch_one(&mut **tx).await?;
                ensure!(!active, "input: 该标签已有任务，请在审核与冲突中处理");
                let n = tags::schedule(tx, kb, Some(vec![key])).await?;
                ensure!(n == 1, "input: 该标签已没有可用原文");
                return Ok(json!({"queued":n}));
            }
            "configure_ocr" => return ocr::configure(tx, kb, &v).await,
            "configure" => {
                let deps = ids(&v, "dependencies")?;
                for d in &deps {
                    let valid:bool=sqlx::query_scalar("WITH RECURSIVE edges(id) AS (SELECT kb_id FROM personal_access WHERE user_id=$1 AND kb_id=$2 UNION SELECT unnest(a.dependencies) FROM personal_libraries a JOIN edges ON edges.id=a.kb) SELECT count(*)>0 AND NOT bool_or(id=$3) FROM edges").bind(user).bind(d).bind(kb).fetch_one(&mut **tx).await?;
                    ensure!(valid, "input: cyclic or unavailable dependency");
                }
                ensure!(
                    matches!(v["policy"].as_str(), Some("auto" | "semi" | "review")),
                    "input: 无效的整理策略"
                );
                let (generator, generation, changed) =
                    self.binding(tx, &v, &access, "generator").await?;
                let (embedder, embedding, vector_changed) =
                    self.binding(tx, &v, &access, "embedder").await?;
                let expanded = deps.iter().any(|d| {
                    !access["dependencies"]
                        .as_array()
                        .is_some_and(|current| current.contains(&json!(d)))
                });
                let rebuild = changed || v["rebuild"] == true;
                if generator.is_some() && (rebuild || expanded)
                    || embedder.is_some() && (vector_changed || expanded)
                {
                    ensure!(
                        v["consent"] == true,
                        "input: 请先确认模型目标和资料外发范围"
                    );
                }
                let revision:Uuid=sqlx::query_scalar(
                    "UPDATE personal_libraries SET dependencies=$2,policy=$3,generator=$4,embedder=$5,
                     generator_target=$6,embedder_target=$7,settings_revision=gen_random_uuid()
                     WHERE kb=$1 AND settings_revision=$8 RETURNING settings_revision")
                    .bind(kb).bind(deps).bind(strval(&v,"policy")?).bind(generator).bind(embedder)
                    .bind(generation).bind(embedding).bind(uuid(&v,"expected")?)
                    .fetch_optional(&mut **tx).await?.context("input: 知识库设置已更改，请重新核对")?;
                if vector_changed {
                    // An old alias can share the new model's profile. Never
                    // inherit its paused jobs or accept its in-flight results.
                    sqlx::query(
                        "DELETE FROM passage_jobs j USING revisions r, items i
                        WHERE j.revision=r.id AND i.id=r.item AND i.kb=$1",
                    )
                    .bind(kb)
                    .execute(&mut **tx)
                    .await?;
                }
                if rebuild {
                    tags::refresh(tx, kb, None).await?;
                }
                return Ok(json!({"kb":kb,"settings_revision":revision}));
            }
            "delete_item" => {
                sqlx::query("UPDATE items SET deleted=true WHERE id=$1")
                    .bind(item)
                    .execute(&mut **tx)
                    .await?;
                if !wiki {
                    tags::refresh(tx, kb, Some(current.into_iter().collect())).await?;
                }
                return Ok(json!({"id":item,"version":current}));
            }
            "synthesize" => {
                let refs = ids(&v, "sources")?;
                ensure!(
                    !refs.is_empty() && refs.len() <= 30,
                    "input: select 1 to 30 original versions"
                );
                ensure!(
                    strval(&v, "title")?.chars().count() <= 255,
                    "input: 标题不能超过 255 字"
                );
                let model = strval(&access, "generator")?;
                let id:Uuid=sqlx::query_scalar("INSERT INTO wiki_tasks(source,model,destination,evidence,topic) VALUES($1,$2,$3,$4,$5) RETURNING id").bind(refs[0]).bind(model).bind(kb).bind(refs).bind(strval(&v,"title")?).fetch_one(&mut **tx).await?;
                ensure!(
                    sqlx::query_scalar::<_, bool>(
                        "SELECT EXISTS(SELECT FROM available_tasks WHERE id=$1 AND user_id=$2)"
                    )
                    .bind(id)
                    .bind(user)
                    .fetch_one(&mut **tx)
                    .await?,
                    "input: verify sources, dependencies and matching model settings"
                );
                return Ok(json!({"task":id}));
            }
            "authority" => {
                let id = uuid(&v, "id")?;
                let weight: i16 = serde_json::from_value(v["weight"].clone())
                    .context("input: 权威等级必须是 0–32767 的整数")?;
                ensure!(weight >= 0, "input: 权威等级必须是 0–32767 的整数");
                sqlx::query_scalar::<_,Uuid>("UPDATE items SET authority=$1 WHERE id=$2 AND kb=$3 AND current_id=$4 AND kind='document' AND NOT deleted RETURNING id").bind(weight).bind(id).bind(kb).bind(uuid(&v,"expected")?).fetch_one(&mut **tx).await?;
                return Ok(json!({"id":id}));
            }
            "report_conflict" => {
                let exists:bool=sqlx::query_scalar("SELECT EXISTS(SELECT FROM disputes WHERE kb=$1 AND decision IS NULL AND ((first_version=$2 AND second_version=$3) OR (first_version=$3 AND second_version=$2)))")
                .bind(kb).bind(uuid(&v,"expected")?).bind(uuid(&v,"version")?).fetch_one(&mut **tx).await?;
                ensure!(!exists, "input: 这两份原文已有待裁定的冲突");
                let id:Uuid=sqlx::query_scalar("INSERT INTO disputes(kb,first_version,second_version,reason) SELECT $1,$2,$3,$4 WHERE (SELECT count(*) FROM live_knowledge WHERE kb=$1 AND kind='document' AND version IN ($2,$3))=2 RETURNING id").bind(kb).bind(uuid(&v,"expected")?).bind(uuid(&v,"version")?).bind(strval(&v,"reason")?).fetch_optional(&mut **tx).await?.context("input: 请选择同库的两份不同原文，版本须为最新")?;
                let winner:Option<Uuid>=sqlx::query_scalar("UPDATE disputes d SET winner=CASE WHEN a.authority>b.authority THEN a.current_id ELSE b.current_id END,decision='按来源权威等级自动裁定' FROM items a,items b WHERE d.id=$1 AND a.current_id=d.first_version AND b.current_id=d.second_version AND a.authority<>b.authority RETURNING d.winner").bind(id).fetch_optional(&mut **tx).await?;
                return Ok(json!({"id":id,"winner":winner}));
            }
            "resolve_conflict" => {
                let id = uuid(&v, "id")?;
                sqlx::query_scalar::<_,Uuid>("UPDATE disputes SET decision=$1,resolved_by=$2 WHERE id=$3 AND kb=$4 AND decision IS NULL AND EXISTS(SELECT FROM current_disputes WHERE id=$3 AND user_id=$2) RETURNING id").bind(strval(&v,"decision")?).bind(user).bind(id).bind(kb).fetch_optional(&mut **tx).await?.context("input: 冲突已处理或来源已变更，请刷新")?;
                return Ok(json!({"id":id}));
            }
            "review" => return self.review(tx, user, kb, v).await,
            _ => {}
        }
        let explicit_links = op != "restore_version" && v.get("links").is_some();
        let mut automatic = !wiki && create;
        if create {
            sqlx::query("INSERT INTO items(id,kb,kind) VALUES($1,$2,$3)")
                .bind(item)
                .bind(kb)
                .bind(if wiki { "wiki" } else { "document" })
                .execute(&mut **tx)
                .await?;
        } else {
            let ver = if op == "restore_version" {
                ensure!(access["can_history"] == true, "input: no history");
                uuid(&v, "version")?
            } else {
                current.context("input: missing version")?
            };
            let old: Value =
                sqlx::query_scalar(
                     "SELECT jsonb_build_object('title',title,'body',CASE WHEN $3 THEN body END,
                          'tags',tags,'links',links,'sources',sources,'automatic_tags',automatic_tags)
                      FROM revisions WHERE id=$1 AND item=$2"
                ).bind(ver)
                    .bind(item)
                    .bind(op=="restore_version" || v.get("body").is_none())
                    .fetch_one(&mut **tx)
                    .await?;
            automatic = !wiki
                && old["automatic_tags"] == true
                && (op == "restore_version" || v.get("tags").is_none() || v["tags"] == old["tags"]);
            for k in ["title", "body", "tags", "links", "sources"] {
                if op == "restore_version" || v.get(k).is_none() {
                    v[k] = old[k].clone();
                }
            }
        }
        let sources = if v.get("sources").is_some() {
            ids(&v, "sources")?
        } else {
            vec![]
        };
        ensure!(
            wiki || sources.is_empty(),
            "input: original cannot depend on Wiki"
        );
        if let Some(key) = &wiki_tag {
            let valid: bool = sqlx::query_scalar("SELECT tag_sources_match($1,$2,$3)")
                .bind(kb)
                .bind(key)
                .bind(&sources)
                .fetch_one(&mut **tx)
                .await?;
            ensure!(
                valid,
                "input: 标签 Wiki 的来源由原文标签决定，请先在标签目录中更新页面"
            );
            if op == "restore_version" {
                let occupied:bool=sqlx::query_scalar(
                    "SELECT EXISTS(SELECT FROM items WHERE kb=$1 AND wiki_tag=$2 AND id<>$3 AND NOT deleted)"
                ).bind(kb).bind(key).bind(item).fetch_one(&mut **tx).await?;
                ensure!(!occupied, "input: 此标签已有新的 Wiki，无法恢复重复页面");
            }
        }
        let links = if v.get("links").is_some() {
            ids(&v, "links")?
        } else {
            vec![]
        };
        // Missing inherited links are harmless. Validate explicit changes in
        // one query, preserving document order even for large tag pages.
        let links =
            if links.is_empty() {
                links
            } else {
                let visible:Vec<Uuid>=sqlx::query_scalar(
                "SELECT id FROM live_knowledge WHERE user_id=$1 AND kb=$2 AND id=ANY($3) AND id<>$4
                 ORDER BY array_position($3,id)"
            ).bind(user).bind(kb).bind(&links).bind(item).fetch_all(&mut **tx).await?;
                ensure!(
                    !explicit_links || visible.len() == links.len(),
                    "input: invalid link"
                );
                visible
            };
        let mut tags = tags::normalize(
            serde_json::from_value(v.get("tags").cloned().unwrap_or(json!([])))
                .context("input: invalid tags")?,
        )?;
        if create && !tags.is_empty() {
            automatic = false;
        }
        if !wiki && op != "restore_version" && v.get("tag_mode").is_some() {
            automatic = match v["tag_mode"].as_str() {
                Some("auto") => true,
                Some("manual") => false,
                _ => anyhow::bail!("input: 无效的标签模式"),
            };
        }
        if automatic && op != "restore_version" {
            tags = tags::extract(strval(&v, "title")?, strval(&v, "body")?);
        }
        let version = save(
            tx,
            user,
            item,
            origin,
            Revision {
                title: strval(&v, "title")?,
                body: strval(&v, "body")?,
                tags,
                links,
                sources,
                wiki,
            },
            prepared,
        )
        .await?;
        if automatic {
            sqlx::query("UPDATE revisions SET automatic_tags=true WHERE id=$1")
                .bind(version)
                .execute(&mut **tx)
                .await?;
        }
        if wiki && current.is_some() {
            // A manually saved revision supersedes any outstanding proposal.
            sqlx::query("UPDATE wiki_tasks SET state='superseded',draft=NULL
                         WHERE (target=$1 OR (destination=$2 AND tag_key=$3)) AND state IN ('queued','review','failed')")
                .bind(item).bind(kb).bind(&wiki_tag).execute(&mut **tx).await?;
        }
        if !wiki {
            tags::refresh(tx, kb, Some(current.into_iter().chain([version]).collect())).await?;
            sqlx::query(include_str!("rebuild.sql"))
                .bind(item)
                .bind(version)
                .bind(user)
                .execute(&mut **tx)
                .await?;
        }
        let duplicate:bool=sqlx::query_scalar("SELECT EXISTS(SELECT FROM live_knowledge l JOIN revisions r ON l.version=r.id WHERE l.kb=$1 AND l.id<>$2 AND r.digest=(SELECT digest FROM revisions WHERE id=$3))").bind(kb).bind(item).bind(version).fetch_one(&mut **tx).await?;
        Ok(json!({"id":item,"version":version,"duplicate":duplicate}))
    }
}
pub(super) struct Revision<'a> {
    pub title: &'a str,
    pub body: &'a str,
    pub tags: Vec<String>,
    pub links: Vec<Uuid>,
    pub sources: Vec<Uuid>,
    pub wiki: bool,
}
pub(super) struct Prepared {
    digest: String,
    passages: Vec<Passage>,
}
struct Passage {
    section: Value,
    body: String,
    terms: String,
    start: i64,
    end: i64,
    page: Option<i32>,
}
async fn workspace(tx: &mut Tx<'_>, user: Uuid) -> Result<Uuid> {
    Ok(sqlx::query_scalar("SELECT w.id FROM workspaces w JOIN users u ON u.id=w.owner_id WHERE u.id=$1 AND NOT u.disabled AND NOT u.suspended FOR SHARE OF u")
        .bind(user).fetch_one(&mut **tx).await?)
}
async fn prepare(title: &str, body: &str, wiki: bool) -> Result<Prepared> {
    ensure!(title.chars().count() <= 255, "input: 标题不能超过 255 字");
    let extension = title
        .rsplit_once('.')
        .map(|(_, ext)| ext.to_ascii_lowercase());
    let ext = if wiki {
        "md"
    } else {
        match extension.as_deref() {
            Some("markdown" | "md") => "md",
            Some("csv") => "csv",
            Some("json") => "json",
            _ => "txt",
        }
    };
    // Tokenizing a large original must not stall unrelated HTTP requests
    // or the Wiki worker. Each batch retains the parser's global ordinals.
    let original = body.to_owned();
    let (digest, passages) = tokio::task::spawn_blocking(move || -> Result<_> {
        let paged = ext == "txt" && original.contains('\x0c');
        let mut passages = vec![];
        let mut offset = 0;
        for (index, page) in original
            .splitn(if paged { usize::MAX } else { 1 }, '\x0c')
            .enumerate()
        {
            if !page.trim().is_empty() {
                for chunk in parser::parse(ext, page, Default::default())
                    .context("input: invalid content")?
                {
                    passages.push(Passage {
                        section: json!(chunk.section),
                        body: chunk.text,
                        terms: keywords(&chunk.input).0,
                        start: (offset + chunk.range.start) as i64,
                        end: (offset + chunk.range.end) as i64,
                        page: paged.then_some((index + 1) as i32),
                    });
                }
            }
            offset += page.len() + 1;
        }
        ensure!(!passages.is_empty(), "input: no passages");
        let digest = hash(original.as_bytes());
        Ok((digest, passages))
    })
    .await??;
    Ok(Prepared { digest, passages })
}
pub(super) async fn save(
    tx: &mut Tx<'_>,
    user: Uuid,
    item: Uuid,
    origin: &str,
    r: Revision<'_>,
    prepared: Option<Prepared>,
) -> Result<Uuid> {
    let Prepared { digest, passages } = match prepared {
        Some(index) => index,
        None => prepare(r.title, r.body, r.wiki).await?,
    };
    let version: Uuid = sqlx::query_scalar(
        "INSERT INTO revisions(item,title,body,tags,links,sources,digest,author_id,origin)
         VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9) RETURNING id",
    )
    .bind(item)
    .bind(r.title)
    .bind(r.body)
    .bind(r.tags)
    .bind(r.links)
    .bind(r.sources)
    .bind(digest)
    .bind(user)
    .bind(origin)
    .fetch_one(&mut **tx)
    .await?;
    const BATCH: usize = 128;
    for (index, batch) in passages.chunks(BATCH).enumerate() {
        let start = i32::try_from(index * BATCH)?;
        let sections = batch.iter().map(|c| &c.section).collect::<Vec<_>>();
        let bodies = batch.iter().map(|c| c.body.as_str()).collect::<Vec<_>>();
        let terms = batch.iter().map(|c| c.terms.as_str()).collect::<Vec<_>>();
        sqlx::query(
            "INSERT INTO passages(revision,ordinal,section,body,terms,byte_start,byte_end,page_number)
             SELECT $1, $2::int+n::int-1, section,body,to_tsvector('simple',terms),lo,hi,page
             FROM unnest($3::jsonb[], $4::text[], $5::text[], $6::bigint[], $7::bigint[], $8::int[])
               WITH ORDINALITY AS t(section,body,terms,lo,hi,page,n)",
        )
        .bind(version)
        .bind(start)
        .bind(sections)
        .bind(bodies)
        .bind(terms)
        .bind(batch.iter().map(|c|c.start).collect::<Vec<_>>())
        .bind(batch.iter().map(|c|c.end).collect::<Vec<_>>())
        .bind(batch.iter().map(|c|c.page).collect::<Vec<_>>())
        .execute(&mut **tx)
        .await?;
    }
    sqlx::query("UPDATE items SET current_id=$1,deleted=false WHERE id=$2")
        .bind(version)
        .bind(item)
        .execute(&mut **tx)
        .await?;
    ensure!(
        sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(SELECT FROM live_knowledge WHERE version=$1 AND user_id=$2)"
        )
        .bind(version)
        .bind(user)
        .fetch_one(&mut **tx)
        .await?,
        "input: invalid, outdated or unauthorized source"
    );
    Ok(version)
}
