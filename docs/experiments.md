# Probe 与 Lab 隔离实验

日常使用请看[个人版指南](personal.md)。以下命令从项目根目录执行，先运行 `cargo build --locked`。仅使用专用测试资料、密钥及数据库，实验权限与个人版互相隔离。

## Phase 0 · MCP 验证

以下步骤在同一终端执行。local 模式限制在回环地址，只接受本次生成的测试密钥签发的短期令牌。不要将 local 模式反向代理到公网。

```sh
export SHIORIUM_MODE=local
export SHIORIUM_TEST_SECRET="$(openssl rand -hex 32)"
export SHIORIUM_POLICY="$PWD/target/access.json"
cp fixtures/access.json "$SHIORIUM_POLICY"
export TOKEN="$(target/debug/shiorium test-token alice)"
target/debug/shiorium probe &
PROBE_PID=$!
```

```sh
curl -fsS http://127.0.0.1:8787/.well-known/oauth-protected-resource/mcp
curl -fsS http://127.0.0.1:8787/mcp \
  -H "Authorization: Bearer $TOKEN" \
  -H 'Content-Type: application/json' \
  -H 'Accept: application/json, text/event-stream' \
  --data '{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"search","arguments":{"query":"审批"}}}'
```

可用工具为 `ping`、`whoami`、`search(query)` 和 `fetch(id)`。前两项只用于 Phase 0。将 alice 换成 bob 生成第二个令牌。Alice 只能查项目蓝图，Bob 只能查配置手册。来源地址同样要求 Bearer 请求头，当前还没有浏览器登录会话。无凭据访问返回 401。

服务每次请求读取策略文件。将副本中的 `versions.planning` 改为 2 后，旧 ID 失效。为 alice 增加 `"history":["planning"]` 后旧 ID 可读且来源提供新版入口。再清空她的 read 数组或设置 disabled 为 true，原令牌不能继续读取资料。验证后用 `kill -INT "$PROBE_PID"` 停止本次服务。

将模式改为 jwks 可在隔离环境使用外部签发的访问令牌。指定 HTTPS 服务源站、精确 issuer、受信任 JWKS 文件和以真实 subject 为键的私有策略文件。受众为源站加 `/mcp`，作用域为 `knowledge:read`。只信任配置文件内的签名公钥。此路径尚未实现自动密钥发现、Web 登录或 Logto 事件处理。[真实联调清单](verification.md)列出剩余验证。

## Phase 1 · 独立索引实验

使用专用空数据库 shiorium_test，需要安装 PostgreSQL 的 vector 和 pg_trgm 扩展，测试账号需要在该数据库执行迁移与创建扩展的权限。不要使用生产数据库。以下示例假定该测试库允许当前本地账号连接，可按测试环境替换 URL。

```sh
export SHIORIUM_TEST_DATABASE_URL='postgresql://localhost/shiorium_test'
export SHIORIUM_LOCAL_STORE="$PWD/target/lab-objects"
export SHIORIUM_LAB_PROVIDER=offline
mkdir -p "$SHIORIUM_LOCAL_STORE"
cargo test --locked --test database -- --ignored
target/debug/shiorium lab init
target/debug/shiorium lab add fixtures/planning-v1.md fixtures/configuration.md fixtures/fields.md
target/debug/shiorium lab work
target/debug/shiorium lab jobs
target/debug/shiorium lab search hybrid 'ITEM_CODE 字段是做什么的'
target/debug/shiorium lab evaluate fixtures/questions.json
```

- init 创建本地实验用户和知识库，仅供有数据库操作权的开发者使用。add 接受多个 UTF-8 文件，按文件名区分文档，同名更新产生新版本。当前单文件限制 64 MiB。原始文件按库和 SHA-256 存储。
- work 处理当前可领取的任务后退出。失败任务间隔 10 秒重试，需再次调用 work，三次失败后转终态。支持 `lab cancel VERSION_ID` 和 `lab retry VERSION_ID`。仅最新一次提交可重试。用 `lab fetch CHUNK_ID` 获取有权读取的原文片段。
- search 支持 keyword、vector 和 hybrid。默认 offline 使用 64 维确定性测试向量，验证程序和 SQL。其分数不能用于推断实际语义质量。evaluate 比较关键词、向量、普通 RRF 和标识符加权 RRF。问题集格式见 fixtures/questions.json。私有样本、查询及结果只放在受保护的本地目录。
- 要测试 S3 兼容存储，取消 SHIORIUM_LOCAL_STORE 并提供 .env.example 中的 S3 配置。使用专用测试桶。不同存储后端要使用各自的测试数据，切换配置不会搬迁原件。
- 显式选择 `SHIORIUM_LAB_PROVIDER=openai`、设置 OPENAI_API_KEY 后，work 和向量查询会发送片段或问题并可能产生费用。只使用获准外发的资料。在新测试库中进行，或重新添加所有文件并完成重建。不能直接比较不同模型生成的向量。当前使用 cl100k_base 计数，兼容服务须核对其分词器和输入限制。

## 本地 Web 界面

在项目根目录设置上述专用测试数据库的 `SHIORIUM_TEST_DATABASE_URL`，使用 Node.js 22.12+ 和 npm 构建 Svelte 前端。目录迁移使用 PostgreSQL 15 及以上的 `UNIQUE NULLS NOT DISTINCT`。已有实验库也需要执行一次 `lab init` 以应用迁移，已有文档自动归入根目录。启动后可直接在网页上传文件，无需预先导入示例。

```sh
npm --prefix frontend ci
npm --prefix frontend run build
export SHIORIUM_LAB_PROVIDER=offline
export SHIORIUM_LOCAL_STORE="${SHIORIUM_LOCAL_STORE:-$PWD/target/lab-objects}"
mkdir -p "$SHIORIUM_LOCAL_STORE"
cargo build --locked
target/debug/shiorium lab init
target/debug/shiorium lab web
```

打开 [Shiorium 本地界面](http://127.0.0.1:8788/)。可用 `SHIORIUM_WEB_PORT` 修改端口。开发时在另一个终端运行 `npm --prefix frontend run dev` 自动重建，刷新浏览器即可。使用本页的示例数据时，可在另一个终端运行 `node scripts/verify-web.mjs` 检查访问限制、概览、检索和切片定位。

- 概览统计当前实验库的文档、版本、生效切片及其 UTF-8 文本字节数。文本大小包含重叠片段，不计入原件、向量和索引。右上角可手动刷新数据、切换中英文，配色跟随系统。
- 在「知识库管理」新建知识库、修改名称和描述、进入或删除知识库。左侧可切换知识库，浏览器记住上次选择。所有文档、任务和检索均限定在当前库。CLI 依赖默认库 `local-lab`，网页可编辑其名称和描述，保留该库不可删除。
- 在「文档管理」点击「新建文件夹」，进入文件夹后可以继续建子目录。点击左侧目录树或顶部路径切换目录。文件名筛选针对当前目录，检索测试覆盖整个知识库。
- 拖动文件名至列表中的文件夹、左侧目录树或顶部路径，拖至当前知识库名可移回根目录。也可使用行尾的「移动文件」按钮。移动仅限同一知识库，保留文档 ID、版本、索引和引用。不同目录可存放同名文件，目标重名时拒绝移动。
- 在父目录中可重命名或删除文件夹。删除会永久移除全部子目录、文件、版本和索引。非空目录需要输入名称确认，内容变更后须重新核对。新建目录需要上传权限，重命名和移动需要修改权限，删除需要删除权限。
- 在「文档管理」点击上传，可多选或拖放 UTF-8 编码的 Markdown、TXT、JSON、CSV，每份最大 64 MiB。每个文件独立提交，后台自动索引，查看「索引任务」可了解进度和错误。CLI 提交的任务仍需运行 `lab work`。同名文件更新需有修改权限，同内容和相同索引配置会跳过，失败版本可重新上传。新索引发布前保留上一生效版本。
- 文件可筛选、排序、预览、下载生效版本、重命名和删除。重命名保留扩展名、版本和切片 ID。删除文件会删除全部版本和索引，引用失效。删除知识库需要输入库名确认，包含其中全部文档。未共享的本地原件由后台回收。历史任务仅链接到当前生效版本。
- 按 ⌘K 或 Ctrl+K 打开检索测试。切换混合、关键词和向量模式可对同一查询重跑检索，点击结果定位原文。离线向量仅用于验证流程。

**本地权限边界**　服务只监听 127.0.0.1，固定使用实验库的 operator 身份，每次请求检查账户状态和库级权限。尚未接入浏览器登录，本机能访问该端口的进程均可使用该身份，包括删除数据。仅在可信单机运行，不要代理到公网。管理和原件下载仅在设置 `SHIORIUM_LOCAL_STORE` 时启用，必须和该测试库的 CLI 使用同一目录。未设置时界面只读，不通过网页操作 S3。MCP 工具保持只读。

运行 `node scripts/verify-management.mjs` 可验证管理接口。脚本创建随机命名的临时知识库，检查隔离、批量文件流程、冲突、版本切换、多级目录、移动和递归删除，结束时清理本次创建的库。
