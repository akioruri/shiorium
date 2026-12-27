# Shiorium 技术设计

> 以下为早期 probe / lab 设计与验证记录。当前功能见[功能与处理逻辑](features.md)，部署与验收见[个人版说明](personal.md)。

Shiorium 把受权限保护的知识库提供给 ChatGPT、Codex 和其他 MCP 客户端。它返回原文、章节和可核对的来源，不生成业务答案。PLM 只是测试示例。本文描述目标架构，实际完成度见 [任务清单](tasks.md)。

## 两条验证路径

- Phase 0 用 Axum、Tokio 和 rmcp 提供 Streamable HTTP。固定样本来自两个互不授权的知识库，共用一个检索词。其中一份样本有两个版本。先验证 OAuth 发现、工具调用、权限和引用，再对接真实索引。诊断工具只用于技术验证。
- Phase 1 可以独立处理文档。PostgreSQL 持久化元数据、任务、权限、全文和向量索引，RustFS 保存原件。使用本地测试替身时标明实际覆盖范围。只有真实双账号 OAuth 通过后才实施完整认证模块。

## 请求和数据流

1. 反向代理终止 HTTPS。Shiorium 是资源服务器，发布受保护资源元数据并返回带发现地址的 401。外部身份服务负责登录、客户端注册及授权码和 PKCE S256。校验签名、签发方、资源受众、过期时间和作用域。不能用 ID Token 代替 Access Token。
2. 按签发方和主体标识定位用户。每次读取都要核对当前用户状态和知识库权限。读取包含检索与全文，下载原件和历史版本另行授权。历史下载同时需要三项权限。管理员和维护者在各自范围内默认可读历史版本。普通用户默认无权访问。上传、修改、删除、重建、知识库管理和用户管理分别检查。
3. 文件先按内容哈希存入对应知识库的私有对象空间，再登记新版本和索引任务。Markdown 保留标题路径、表格表头、代码围栏、图片链接、原文字节范围，另支持 TXT、JSON 和 CSV。切片默认目标 800、上限 1500、重叠 100 Tokens。不得修改原件。只将获准处理的正文和查询发给向量化服务。
4. 后台任务从 PostgreSQL 领取，限制并发、记录进度和实际 Token 使用量。按服务、模型、维度和实际输入哈希缓存，默认使用 OpenAI text-embedding-3-small、1536 维、每批 32 片。配置变化标记重建。完成后事务切换版本。索引超时、取消、服务重启和版本竞争见 [数据库设计](database.md)。
5. 限定有权访问的知识库、生效版本、文档和章节后再排序。PostgreSQL 全文、中文分词和 pg_trgm 配合 pgvector 余弦检索，用 RRF 融合，完整标识符额外加权。不同模型的向量不能直接比较。混合模式向量化失败时标明降级为关键词，即使结果为空。纯向量失败应明确报错。对候选去重，相邻片段同样受权限约束。
6. search(query) 和 fetch(id) 提供标准检索。search_advanced 另支持库、文档、模式和数量筛选。list_knowledge_bases、list_documents、get_document 提供受控浏览。所有工具只读。结果 ID 和 URL 固定在原版本片段，旧版可跳转最新版。失权时拒绝访问，已清理的版本不得替换成新正文。

## 正式部署边界

- 管理后台用 Svelte、TypeScript 和 Vite 构建，Rust 托管静态资源。首次通过 Logto 登录后，输入一次性部署密钥绑定管理员，事务保证只有一个成功者。密钥不出现在 URL 和日志中。
- 本地撤权从下一请求生效。外部停用从 Webhook 验签并更新本地状态后生效。重复、延迟和乱序通知不能复活被禁账号。可选的 shiorium sync-users 由外部定时调用，只有该任务持有 Logto 管理凭据。外部恢复不能覆盖本地禁用。
- 生产采用非 root 多阶段 Docker 镜像，目标 linux/amd64 和 linux/arm64。支持自有 PostgreSQL、RustFS、Logto 和 Nginx Proxy Manager。所有机密由受保护文件或环境注入，日志不得含凭据、正文或完整敏感查询。来源视为非可信数据，预览转义，限制上传、出站请求、路径和请求频率。
- 首版从 1 万有效切片、2 并发建立基线，再以 N100、10 万有效切片、5 并发验收。区分本地耗时和外部调用，报告吞吐、错误率、降级、p50/p95、资源与召回。通用评测集可公开，业务评测数据和结果仅在本地管理。

## 接口依据

[OpenAI 检索与引用](https://developers.openai.com/api/docs/mcp) · [OpenAI OAuth](https://developers.openai.com/plugins/build/auth) · [MCP 授权](https://modelcontextprotocol.io/specification/latest/basic/authorization) · [Logto 事件](https://docs.logto.io/developers/webhooks/webhooks-events) · [OpenAI Embeddings](https://developers.openai.com/api/reference/resources/embeddings/methods/create)
