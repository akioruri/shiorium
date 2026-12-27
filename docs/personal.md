# Shiorium 个人版

先看[功能与处理逻辑](features.md)，了解从上传到生成、检索、审核及修复的完整流程。当前个人版每个数据库只允许一个所有者。旧 lab、probe 仍用于回归测试，个人版既不读取固定实验身份，也不把实验权限当作实际用户权限。

## Mac 本机运行，连接已有 PostgreSQL

使用独立数据库，先由管理员在目标库安装 vector 和 pg_trgm，应用用户需有建表和迁移权限。在仓库根目录创建权限为 600 的 .env，仅使用可信 Bash 赋值。两个密钥分别用 openssl rand -hex 32 生成一次并保存。

```sh
SHIORIUM_DATABASE_URL='postgresql://shiorium@数据库主机:5432/shiorium'
PGPASSWORD='数据库密码'
SHIORIUM_LOGIN_KEY='固定登录密钥'
SHIORIUM_SETTINGS_KEY='独立的设置加密密钥'
```

首次对空库运行 `bash scripts/personal-external.sh init`，日常启动运行 `bash scripts/personal-external.sh`。打开 http://127.0.0.1:8787/ 输入 SHIORIUM_LOGIN_KEY 的值。该密钥授予 owner 读写权限，替代短期令牌，至少 32 个无空格可打印 ASCII 字符。更换后重启生效。保留原有 SHIORIUM_SETTINGS_KEY 以读取加密配置。脚本不会启停数据库或迁移旧实例的数据。

## 本机启动（专用数据库）

在仓库根目录运行。需要 Cargo、Rust 1.95 或以上，以及带 pgvector 和 pg_trgm 的 PostgreSQL 15 或以上。可用 SHIORIUM_PG_BIN 指定兼容的二进制目录。未指定时优先使用已有的 target/pgbuild/install/bin，否则从 PATH 查找。数据库主版本必须与数据目录相符。

```sh
bash scripts/personal-local.sh
```

打开 http://127.0.0.1:8787/ 。在另一个终端运行以下命令，把输出的短期令牌粘贴到登录框。令牌有效期 15 分钟，有本机所有者的读写权限，不要发送给他人。

```sh
bash scripts/personal-local.sh token
```

## 资料与知识库

- 在侧栏点「新建库」填写名称与简介。进入知识库后，点标题旁的「管理」修改信息、配置模型与跨库依赖，或删除知识库。
- 点「上传文件」或将多个文件拖到资料列表。确认目标知识库、外发提示和待上传文件。可填写统一的手动标签，留空时逐份自动提取。点「开始上传」，失败时可只重试未成功的文件。普通上传会给同名文件分配独立文档 ID。
- 点文件名阅读资料。用「编辑」修改标题、正文、标签和关联。若已在本地修改文件，可在目标文档的「⋯」菜单选择「上传新版本」，保留原名称、手工标签、关联及版本记录，自动标签按新内容重新提取。历史版本可恢复为新版本。
- 点「新建」可直接撰写文档或 Wiki。编辑 Wiki 时可在来源栏选择原文版本。原文更新会使引用旧版本的页面暂时不可见。
- 删除资料或整个知识库都需要确认。可在侧栏「回收站」中恢复。删除知识库会暂停访问其中的资料及其跨库引用，恢复后仍按当前权限和来源版本判断可见性。

## 标签与 Wiki

上传文件、导入实验库或新建未填写标签的文档后，服务用本地分词从标题和正文前 64,000 字节提取最多 3 个关键词。标题和 Markdown 小标题中的词权重较高，保留 ITEM_CODE 等字段名。纯数字、符号或没有合适关键词的资料可能没有自动标签，可在编辑器中补充。手动标签用中英文逗号分隔，每个最多 64 字，每份资料最多 32 个。编辑时输入标签会切换为手动维护，手动清空会保留未标记状态。如需重新提取，在编辑器选择「自动提取」后保存。

同库的同一标签对应一个自动 Wiki，忽略首尾空格及英文大小写。例如两份原文分别带有「采购、审批」和「采购、合同」时，生成采购、审批、合同三个页面，其中采购页引用两份原文。点击列表或阅读页的文档标签可直接打开已发布的页面。手写页面和手动选源合成的页面独立管理。

- 侧栏「标签目录」按库统计每个标签下的原文数量，可搜索标签、筛选未标记资料、打开 Wiki、查看任务状态或单独重建。点击标签名后可继续按关键词搜索原文。
- 没有生成模型时，Wiki 在本地展示关联原文的摘录，最多展示前 40 份，每份截取 240 字，可从来源栏打开所有原文。选择生成模型后，系统按标签将同库原文节选交给该模型综合。模型调用按标签产生，一份资料可能触发多次调用。
- 标签或正文变更、删除和恢复会重新计算受影响的来源集合。来源全部失效时旧页停止显示。新任务取代未完成的旧任务，原草稿不能继续批准。再次出现相同标签时，仍使用原来的页面 ID，除非该页已移入回收站。
- 默认半自动策略直接发布新页，已有页面的更新进入「审核与冲突」。人工审核策略要求逐页批准。全自动策略也会将人工编辑过的页面和存在未决冲突的资料交给人审核。批准替换现有页时保留历史版本。
- 「模型与跨库依赖 → 重建标签 Wiki」按当前标签重新排队。迁移 0011 会将旧的逐文档自动页移到回收站，保留人工改写的页面。旧版无标签的资料不会因迁移自动外发，可重新上传或手工补充标签。

## 文件解析与预览

Web 通过带用户凭据的 `POST /files` 流式接收文件。上传时指定 `kb`、`name` 和唯一的 `request_id`，替换版本时还要指定 `id` 及 `expected`。新建时可在 `X-Shiorium-Tags` 请求头提供手动标签，格式为 UTF-8 JSON 字符串数组的标准 Base64 编码。重试应沿用相同标签和请求 ID。新原件、静态预览、正文与索引在同一个事务中发布。文件名相同不会触发覆盖。

| 格式 | 预览与检索 |
| --- | --- |
| PDF | 分页、缩放、文字层提取。按知识库策略识别页面 |
| DOC、DOCX、ODT、RTF | 本机 LibreOffice 排版后分页。DOCX 同时从源文件补充缺失段落 |
| PPT、PPTX、ODP | 按幻灯片预览。PPTX 同时读取源文件中的段落，不播放动画或媒体 |
| XLS、XLSX、ODS | 按工作表和行号查看单元格，长表分页。读取单元格内容和公式，预览不执行公式或宏。图表和复杂样式不还原 |
| PNG、JPG、JPEG、WebP | 图片预览和按库配置的 OCR |
| Markdown、TXT、CSV、JSON | 按 UTF-8 正文读取，保留已有文本编辑流程 |

点击文件可切换版式或工作表和解析文本。用搜索框找正文，结果显示命中片段。连续文字命中时，打开资料会尽量定位到对应页面。Web 和 MCP 共用索引，MCP 的 fetch 读取解析文本。上传二进制原件使用 Web。原件下载及预览会按当前版本验证权限，原件下载还要求下载权限。编辑解析文本只校对检索内容。要更改版式或二进制内容，请上传新版本。

### 资源限额

服务读取以下正整数环境变量，更新后需重启。网页通过 `GET /config` 的 `limits` 读取生效值，容量以字节返回。超限时服务会拒绝请求，用户可拆分资料后再试。

| 环境变量 | 默认值 | 生效范围 |
| --- | ---: | --- |
| `SHIORIUM_UPLOAD_MIB` | 256 MiB | 单份上传原件，实际不超过临时空间限额。流式上传逐块计数 |
| `SHIORIUM_EDITOR_MIB` | 16 MiB | 网页新建或保存资料的整个 JSON 请求，含转义字符和元数据 |
| `SHIORIUM_TEXT_MIB` | 32 MiB | 直接上传的 UTF-8 文本、文件提取及 OCR 后的正文 |
| `SHIORIUM_ARCHIVE_MIB` | 512 MiB | Office 等 ZIP 容器声明的解压总量 |
| `SHIORIUM_MAX_PAGES` | 500 页 | PDF、幻灯片及分页表格等的预览页数 |
| `SHIORIUM_TEMP_MIB` | 1024 MiB | 单次转换的临时目录，包含原件、转换产物、预览和正文 |

每进程最多接收和解析两份文件。临时目录在转换中定期检查，写完每页后再次检查。Unix 上还限制转换进程的单个文件大小。两次检查之间仍可能短暂超出目录预算，部署时应保留磁盘余量，并根据内存、临时卷和反向代理调整上限。上传连续 120 秒无数据会中止，单文件转换限时 10 分钟，Office 转换限时 150 秒。加密文件应先解密。MCP 消息另限 2 MiB。

### 安装解析组件

纯文本上传无需 Python。其他格式请使用 Python 3.10 以上的独立环境并安装解析库。Office 还需安装 LibreOffice 及适合文档语言的字体。缺少字体可能影响分页和显示。可在仓库根目录执行以下命令。

```sh
python3 -m venv .venv
.venv/bin/python -m pip install -r scripts/requirements-files.txt
export SHIORIUM_PYTHON="$PWD/.venv/bin/python3"
export SHIORIUM_SOFFICE="$(command -v soffice)"
bash scripts/personal-local.sh
```

本机脚本优先使用显式配置和项目虚拟环境，存在 Codex 桌面运行时时也会探测其中的 Python 与 LibreOffice。直接运行 Rust 服务时请显式配置外部程序的绝对路径，或确保 PATH 中有对应程序。

### 安装本机 RapidOCR

在仓库根目录执行一次以下命令。需要联网下载并校验模型、字典和运行库。安装完成后重启个人服务，打开「系统设置 → 文档解析 → 本机自检」，确认测试图中的 2026 能被识别。

```sh
python3 scripts/install-ocr.py
```

Rust 使用 rapidocr-core、PP-OCRv6 Small 和 ONNX Runtime 1.24.4 在 CPU 上推理。模型在首次使用时加载，识别期间无需联网、GPU 或 API Key。Python 负责安装和文件转换，Office 排版仍使用 LibreOffice。更换模型或动态库后请重启进程。

默认目录为 `data/ocr`。如需自定义目录，在安装和启动时设置同一个绝对路径 `SHIORIUM_OCR_DIR`。离线部署可以提前准备目标平台的整套文件并复制到各实例。安装脚本包含 macOS arm64、Linux x86_64 和 aarch64、Windows x64 和 arm64 的运行库下载配置。自备运行库时，在安装和启动前设置 `SHIORIUM_ORT_LIB` 为动态库绝对路径。只加载可信文件。

### 按知识库配置文档解析

进入知识库，在标题旁点「本地 OCR」或在「管理」中点「文档解析策略」。新库和升级前的库默认使用「自动增强」，增强服务留空，OCR 仅在本机运行。

| 策略 | 识别范围与顺序 |
| --- | --- |
| 仅原生解析 | 读取文件已有文字，跳过 OCR。扫描件仍可预览、下载或手动补录 |
| 自动增强 | 对无文字层的页面先用 RapidOCR。若未识别出文字、运行失败或识别行的平均置信度低于 85%，才尝试已授权的增强服务 |
| 增强优先 | 对无文字层的页面优先调用选定的增强服务。失败或无结果时尝试本机识别 |
| 强制识别 | 逐页重新识别，包括有文字层的页面。选用增强服务时会发送每一页，失败时尝试本机识别。无识别结果时保留已有文字 |

策略适用于图片、PDF 和经排版的文档与幻灯片。表格与纯文本继续使用原生解析。只有页眉或页码的页面也可能被判为已有文字，遇到这种混合扫描件可以选择「强制识别」。

在「系统设置 → 文档解析」填写独立的连接名称、完整接口地址和凭据。可配置以下接口。

- [Mistral OCR](https://docs.mistral.ai/studio/document-processing/process-documents) 默认使用 `https://api.mistral.ai/v1/ocr` 和 `mistral-ocr-latest`，使用 Bearer 密钥。
- [PaddleOCR](https://www.paddleocr.ai/latest/en/version3.x/pipeline_usage/OCR.html) 使用通用 OCR 服务的 `/ocr` 接口，读取文字行。[PaddleOCR-VL](https://www.paddleocr.ai/latest/en/version3.x/pipeline_usage/PaddleOCR-VL.html) 使用 `/layout-parsing` 接口，读取 Markdown 正文。按服务选择 Token、Bearer 或无密钥。

「测试连接」仅发送内置样图。保存连接后，到对应知识库选择增强服务并确认外发范围。服务接收逐页 JPEG，包含该页可见的全部信息，测试和识别都可能收费。地址或协议变更需要新增连接并重新授权。停用时在库中选「不外发」并保存，移除连接前需解除所有绑定。S3、LLM 和 Embedding 的数据流各自由原有设置控制。

策略变更仅影响后续上传和手动重新解析。打开已有文档，点「⋯ → 按当前策略重新解析」，系统从原件生成新版本并更新索引。旧校对内容保存在历史版本中，引用旧版本的 Wiki 会暂停显示。每次重新解析会额外保存一份原件和预览，可能触发已启用的同步或模型任务。阅读页会显示识别来源、回退和缺字页提示。

解析本身无需云服务。使用独立临时目录与转换配置，转换进程只继承必要的环境变量。生产部署应单独隔离转换进程，限制文件访问、网络和资源，尤其在接收不可信原件时。知识库配置了生成或向量模型时，后续处理仍会按已有模型策略使用解析文本。

## 数据与备份

数据库和本地签名密钥保存在 data/personal，可通过 SHIORIUM_PERSONAL_HOME 指定独立目录。PostgreSQL 只监听私有目录套接字。仅在可信单机使用本机令牌模式，不能将该模式转发到公网。先在运行时备份，按 Ctrl+C 停止 Web，再停止专用数据库。

```sh
bash scripts/personal-local.sh backup
bash scripts/personal-local.sh stop
```

将备份另存到受保护的独立存储。恢复时先对全新空库执行 pg_restore -e -d 新库 备份文件，核对 revisions 的数量、摘要、权限及 live_knowledge 查询结果。不要直接覆盖当前数据库。原件正文与版本保存在 PostgreSQL，数据目录以外还要保留配置和本地密钥。清理 target 前必须另备兼容数据库程序。

## 已有 PostgreSQL 和 Logto

仅在这台 Mac 上使用时，个人版允许回环地址通过 HTTP 登录，无需自有域名或本地证书。建议统一使用以下地址：

| 配置位置 | 值 |
| --- | --- |
| `SHIORIUM_ORIGIN` 和 Logto SPA 的 CORS 来源 | `http://127.0.0.1:8787` |
| Logto SPA 的重定向 URI | `http://127.0.0.1:8787/` |
| Logto API 资源标识符 | `http://127.0.0.1:8787/mcp` |

也支持 `localhost`、`127.0.0.0/8` 中的 IPv4 地址和 IPv6 `[::1]`。浏览器地址、端口和 Logto 配置必须一致，监听地址或容器端口映射也要能从该地址访问。使用 Apple Container 时，建议只发布 `-p 127.0.0.1:8787:8080`。局域网和公网源站仍须使用 HTTPS，`SHIORIUM_ISSUER` 始终使用 HTTPS。

按 [Logto 登录配置](nas.md#可选的-logto-登录) 设置四个环境变量。直接运行二进制时还要提供 SHIORIUM_DATABASE_URL 和 SHIORIUM_SETTINGS_KEY。使用独立数据库，执行迁移的账号需有权创建 vector 和 pg_trgm 扩展。

```sh
target/debug/shiorium personal init-if-empty owner
target/debug/shiorium personal
```

1. 个人版自动识别 Logto，初始化和运行时保持 SHIORIUM_BIND 一致。配置指定的 Logto 用户可访问原固定登录空间。不要使用邮箱绑定。旧版显式 SHIORIUM_MODE=jwks 加 SHIORIUM_JWKS_FILE 仍可用于离线验签测试，使用该模式时移除 SHIORIUM_LOGTO_OWNER_ID。
2. Web 使用授权码及 PKCE，访问令牌仅保存在内存。页面刷新或到期后需要重新登录。JWKS 自动更新与访问令牌续期相互独立，尚未接入 Logto 停用事件。
3. 非回环地址需部署 HTTPS 反向代理并保留原始 Host 和 Authorization。个人版入口是根路径，工具地址是 /mcp。发现文档在 /.well-known/oauth-protected-resource/mcp。服务器没有提供独立的 OAuth 注册代理。请在隔离环境验证 ChatGPT 和 Codex 各自的客户端注册、回调和资源参数，不要在兼容性测试中取消鉴权。
4. 逐端验证搜索、读取、创建、更新、删除、恢复。在 Web 观察版本，确认撤权后旧令牌不能继续读写。实际 ChatGPT 或 Codex 的客户端能力、账号权限和授权交互仍须联调。

## 系统设置

侧栏「系统设置」仅供具有写入权限的个人空间所有者使用。运行概览显示数据库版本、S3 同步计数、模型数量、已有向量和 Wiki 任务状态。手动刷新可查看最新进度。上传解析进度仍在上传窗口中显示。失败的 Wiki 任务在「审核与冲突」中重新排队。

向量索引显示最近 50 个当前可见的失败切片和失败总数，可跳转到对应原文，核查后重试。输入被拒绝时暂停这一片，其余切片继续。HTTP 401、403、404 会暂停相应模型，修正或轮换凭据后再试。限流会让相同模型暂缓，临时错误按 15、30、60、120、240 秒退避，连续 6 次失败后等待人工处理。错误信息不展示供应商返回的原文。

若已保存的连接无法解密，系统设置会标记具体连接，`/readyz` 返回 503。请先核对原密钥。未读出的连接仍保留绑定。诊断字段 `keyConfigured` 表示已配置设置密钥，`ready` 还要求所有凭据均可读取，`items[].readable` 表示单项状态。

本机脚本会在个人数据目录创建独立的 settings.key。使用 AES-256-GCM 加密 Web 保存的服务密钥，数据库中保留可读的服务地址、访问标识和模型信息。请把 settings.key 与数据库分别妥善备份。直接部署时为所有实例提供同一个高强度随机环境变量 SHIORIUM_SETTINGS_KEY，至少 32 个字符。密钥丢失后需要重新输入服务凭据。地址仅接受 HTTPS 或本机 http://127.0.0.1。请使用可信服务，避免在 URL 中放入密钥。

- S3 使用路径式访问，填写服务根地址、区域、已有存储桶、Access Key ID 和 Secret Access Key。测试会在 shiorium/probes/ 下写入、读回并删除临时对象。启用同步后，后台自动复制当前可见及新增的二进制原件至 shiorium/originals/，失败后重试。下载优先使用已同步的对象，无法开始读取时回退到 PostgreSQL。数据库保留完整原件和静态预览。关闭同步、删除文档或移除配置都不会清理远端副本。切换目标或清理存储桶前请核对对象及备份。大对象可能需要分段上传权限。
- LLM 和 Embedding 使用 OpenAI 兼容的服务根地址（通常以 /v1 结尾）。填写独立连接名称、模型 ID 和 API Key，嵌入模型还需指定实际输出维度。测试请求只发送固定样本文字，服务商可能收费。保存后到知识库「管理 → 模型与跨库依赖」中绑定。启用 Embedding 后自动为已有和新增的合规切片生成向量，启用 LLM 会按知识库策略处理原文。已有连接可轮换密钥，换模型或地址请新增别名。移除连接前先解除全部知识库绑定。环境变量提供的连接在 Web 上只读。
- 保存和测试是独立操作。连接失败时可先修正设置再测试。S3 测试中断或删除权限不足时，请检查临时对象。向量数量为已有向量的切片总数，切换模型后可能包含等待重算的旧向量。

## 模型池

「模型与跨库依赖」对同一知识库的整组设置做版本校验。其他窗口已保存时，旧窗口会提示冲突并保留输入。请先记下要改的内容，关闭并重开设置，核对最新目标后再提交。绑定或切换模型、扩大外发范围、用外部模型重建标签 Wiki 时会提示确认。服务端校验 `expected`、`generator_target`、`embedder_target` 和需要的 `consent`，模型别名不能代替具体目标。

从 0013 及以前升级时，Web 保存的模型使用原有的连接配置。仅存在于 `SHIORIUM_MODELS` 的旧绑定缺少历史目标，暂停外发，直至逐库核对并重新保存。日后更改同名环境模型的目标也需重新确认。已发出的请求无法撤回，服务会在结果写入前重新核对设置与可见范围。

未在 Web 或环境变量中配置模型时，系统仍可使用全文检索。可在启动前将环境变量 `SHIORIUM_MODELS` 设置为以下 JSON。key_env 只存环境变量名。模型别名要保持与服务商、模型及端点的一一对应，切换服务商时新增别名，不要复用已授权别名。

```json
{
  "summary": {"kind":"generator","base_url":"https://api.example.org/v1","model":"chat-model","key_env":"CHAT_KEY"},
  "vectors": {"kind":"embedder","base_url":"https://api.example.org/v1","model":"embedding-model","key_env":"VECTOR_KEY","dimensions":1536}
}
```

服务使用兼容 chat/completions 和 embeddings 的接口。选择模型前确认文档和查询允许发送到该服务。单库查询使用全文与可用向量的 RRF 融合，跨库查询只执行全文检索，避免把跨库查询广播给不同供应商。模型超时保留全文访问。标签任务按原文数量分配节选长度，选源合成使用所选原文。生成输入合计最多 80,000 字节，超限的生成任务进入失败列表。该限制不影响原件上传或全文检索。

每个库可分别选择模型及全自动、半自动、人工审核。半自动允许自动新增页面，更新已有生成页进入审核。用户通过 MCP 发起的修改按用户权限直接执行。人工改过的页面不会被自动覆盖。「审核与冲突」可展开核对原文，编辑后批准、直接批准、拒绝或重新排队失败项。批准时保留人工维护的页面标题、标签和附加关联。

在目标库设置显式依赖，选择与所有来源库相同的生成模型，再新建 Wiki、输入标题、添加原文版本并点击「从所选原文生成 Wiki」。来源最多 30 项，默认拒绝循环依赖。来源换版后旧页面停止返回，自动合成的页面排队重建。在「审核与冲突 → 待核对」中可查看已换版的来源，在旧正文上编辑并保存新引用。仅当所有来源仍可读、可查历史且页面可编辑时才显示，存在生成任务时先处理该任务。移除依赖会隐藏相关页面，恢复依赖前应再次检查读者范围。

在文档「⋯ → 报告冲突」选择同库另一份原文并填写原因。未决冲突按两份当前原文版本去重，任一方换版或删除后，旧争议不再影响展示和自动发布。报告表示用户已确认适用范围重叠。来源权威等级高者优先，等级相同则等待人工裁定。可对未决的两份原文请求 AI 建议。裁定记录与原文并存。系统未自动识别所有自然语言矛盾或逐条验证生成事实。

## 数据与接口

- 迁移 0004 至 0013 定义个人版的内容、权限、服务连接、审核、冲突与文件存储。0014 至 0017 增加模型目标和设置版本、引用定位、上传与任务租约、失败记录和任务可见性查询。个人版与实验库使用独立的内容表。
- 仅在已备份的实验库副本上执行 personal init 和 personal import-lab 旧库UUID，同时指向原 SHIORIUM_LOCAL_STORE 或 S3。导入校验每个对象的哈希并保留文档 ID、版本 ID、路径和切片。存在未完成任务、缺失对象或重复 ID 时事务回滚。实验库的授权不会迁入个人空间。此操作将指定库的内容交给个人所有者。
- MCP tools/list 提供最新输入结构。[工具清单](features.md#mcp-工具)列出操作和授权范围。list_topics 返回标签、原文数量、可见的 Wiki ID 和生成状态。search 支持 kind 和精确标签 tag，空标签代表未标记，返回条目 ID、当前版本、来源链接和争议标志。fetch 可指定版本，版本过期时拒绝返回新正文。所有写入传入唯一 request_id，重试复用，更新及删除传 expected 当前版本。Web 使用相同命令服务。权限按主体及库检查，客户端不单独维护授权名单。
- `search_mode` 返回 `keyword`、`hybrid` 或 `catalog`。退回关键词时 `warning` 说明向量不可用或模型设置已更改。命中正文时，`passage` 给出从 0 开始的 `ordinal`、章节、可用的 UTF-8 字节范围 `[byte_start,byte_end)` 和从 1 开始的预览页码。调用 `fetch` 时传 `id`、`version` 和整数 `passage` 可取回对应原文，链接格式为 `/#条目ID@版本ID~片段序号`。旧资料位置不唯一时不猜测字节偏移。标题或标签单独命中可能没有正文片段。
- `disputed` 表示有待裁定冲突，`decided` 表示存在有效裁定，`preferred` 标记优先版本，`conflicts` 包含裁定所涉及的当前可见资料。已有 Wiki 会同步展示状态，重建时再带入适用裁定。原文定位能帮助核对，不能自动证明模型的每个结论。
- 编辑器或上传面板内原样重试会复用同一请求 ID。服务在转换前登记二进制上传，重复请求等待已有任务，已提交的请求直接返回回执。主动新建另一份相同资料会获得新 ID。上传租约 90 秒，每 25 秒续租。向量和 Wiki 任务分别使用 1 分钟和 2 分钟的数据库租约。进程在远端已收费、本地未提交时退出，接管后仍可能再次调用，无法保证服务商只计费一次。当前版本未做多实例高可用验收。

## 可复现测试

最近的本地结果和未验收边界见[个人版功能验收](verification.md#个人版功能验收)。

### 完整隔离回归

在仓库根目录运行。除 Rust、Node.js 22.12 以上、npm 和带扩展的 PostgreSQL 之外，需安装 LibreOffice、适用的中英文字体、Python 和 OpenSSL。确保 `initdb`、`pg_ctl`、`psql`、`createdb`、`pg_dump`、`pg_restore` 在 PATH 中，使用能启动非特权数据库的普通账号。

```sh
python3 -m venv .venv
.venv/bin/python -m pip install -r scripts/requirements-files.txt python-docx python-pptx reportlab
.venv/bin/python scripts/install-ocr.py
npm --prefix frontend ci
npm install --prefix target/ui-check --no-save playwright@1.62.1
export NODE_PATH="$PWD/target/ui-check/node_modules"
"$NODE_PATH/.bin/playwright" install chromium --only-shell
bash scripts/regression.sh
```

依赖安装需要联网。测试使用合成文件、本机模型或回环模拟服务，不读取项目 `.env`。脚本默认启动独立的临时 PostgreSQL，做空库迁移、Rust 和前端检查、MCP、临时签名、上传、检索、模型异常、Chromium、断库恢复、备份还原、限额和实验版回归。通过后清理临时数据库，失败时输出诊断目录。Linux 可用 `SHIORIUM_TEST_CJK_FONT` 指定中文字体。

仅在 CI 提供全新一次性 PostgreSQL 服务时设置 `SHIORIUM_REGRESSION_PGPORT`、`PGUSER` 和 `PGPASSWORD`。此模式只连接回环地址并新建命名测试库，遇到同名库会退出。脚本不会停止该服务或清理其中的数据库。真实 Logto、外部客户端、付费模型和 NAS 负载另行验收。

### 单项测试

verify-personal.mjs 覆盖真实 Markdown 上传、批量统一标签、标签目录与检索、删除恢复、过期审核、引用修复、冲突换版和只读权限。可设置 SHIORIUM_TEST_PAGING=1 额外验证 100 条与 101 条的分页边界。启用模拟模型后还验证并发上传淘汰旧结果、人工修订保护和跨库重建。使用独立的空测试库，切勿对有业务数据的实例运行测试脚本。运行 verify-personal.mjs 前在同一环境设置 SHIORIUM_MODE=local、SHIORIUM_TEST_SECRET、SHIORIUM_DATABASE_URL，以 owner 初始化并启动个人服务。该脚本创建测试资料，默认访问 127.0.0.1 的 8787 端口，设置 SHIORIUM_VERIFY_PORT 指定测试端口。

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
node scripts/verify-jwks.mjs
node scripts/verify-personal.mjs
```

文件测试另需 python-docx、python-pptx、reportlab 和 Pillow。在上面的独立测试环境执行以下命令。输出目录必须尚不存在。要同时测试 DOC、XLS、PPT，请在生成前设置并导出 `SHIORIUM_TEST_LEGACY=1`。已启用本地 OCR 时可导出 `SHIORIUM_TEST_OCR=1` 验证扫描图片和混合 PDF 的检索。

```sh
python3 scripts/file-fixtures.py target/files-samples
SHIORIUM_VERIFY_FILES=target/files-samples node scripts/verify-personal.mjs
```

生成样本时可通过 `SHIORIUM_TEST_CJK_FONT` 指向中文字体。存在该字体或系统黑体时会额外校验中文检索。要验证增强服务，在独立测试服务设置专用的 `SHIORIUM_SETTINGS_KEY`，在测试客户端同时设置 `SHIORIUM_TEST_OCR=1` 和 `SHIORIUM_MOCK_OCR=1`。脚本将在回环地址启动模拟接口，检查外发授权、跨库隔离、失败回退、重新解析以及上传重试。

模型回归需要在服务端提供别名 fake 和 vec，两者的 base_url 都为 http://127.0.0.1:18999/v1，分别为 generator 和 embedder，向量维度 3，key_env 指向非空测试值。客户端用 SHIORIUM_MOCK_MODELS=1 node scripts/verify-personal.mjs 启动临时模型服务。签名与撤权测试另建全新 personal_jwks 数据库，设置 SHIORIUM_DATABASE_URL 后运行 node scripts/verify-personal-jwks.mjs，脚本会停用它创建的测试用户。

### 个人版网页回归

在上述本地独立测试库运行个人版，使用同一套本地测试环境变量。脚本需要本机短期令牌模式和已安装的 Playwright Chromium。脚本会创建临时知识库和测试资料，检查上传、标签筛选、草稿修改、引用修复、冲突、只读历史和手机宽度，截图保存在 `target/workspace-test-*`。可以在单独目录安装浏览器测试依赖。

```sh
npm install --prefix target/ui-check --no-save playwright
target/ui-check/node_modules/.bin/playwright install chromium
NODE_PATH="$PWD/target/ui-check/node_modules" node scripts/verify-workspace.mjs
```
