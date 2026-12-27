# Shiorium

**Knowledge, within reach.** 自托管的个人知识库。通过网页或 MCP 保存资料、搜索原文、核对出处。上传后可按标签生成 Wiki，支持审核、冲突裁定和版本恢复。

[功能说明](docs/features.md) · [已有 PostgreSQL](docs/personal.md#mac-本机运行连接已有-postgresql) · [NAS 与 Logto](docs/nas.md) · [验证记录](docs/verification.md)

## 在本机启动个人版

在仓库根目录运行。需要 Rust 1.95 以上、Cargo 和带 pgvector、pg_trgm 的 PostgreSQL 15 以上。可用 `SHIORIUM_PG_BIN` 指向数据库工具目录。脚本默认在 `data/personal` 创建专用数据库，只监听私有套接字。

```sh
bash scripts/personal-local.sh
```

在另一终端获取 15 分钟有效的所有者令牌，打开 [个人知识库](http://127.0.0.1:8787/) 登录。令牌仅供本机使用。

```sh
bash scripts/personal-local.sh token
curl -fsS http://127.0.0.1:8787/readyz
```

新建一个知识库，上传 `fixtures/fields.md`，搜索「ITEM_CODE 字段是做什么的」，打开命中段落。全文检索和本地标签摘录不需要云模型。PDF、Office、图片和扫描页另需[安装文件解析和 RapidOCR 组件](docs/personal.md#安装解析组件)。

已有专用 PostgreSQL 时，按[连接说明](docs/personal.md#mac-本机运行连接已有-postgresql)配置，首次初始化空库用 `bash scripts/personal-external.sh init`，日常用 `bash scripts/personal-external.sh`。二进制本身不会加载 `.env`。

## 备份与停止

专用本地数据库运行时先备份，另存输出的 dump 文件，分别保管 `data/personal/settings.key` 或原有的 `SHIORIUM_SETTINGS_KEY`。在启动终端按 Ctrl+C 停止 Web 后再停止数据库。

```sh
bash scripts/personal-local.sh backup
# 停止 Web 后再执行
bash scripts/personal-local.sh stop
```

升级前先验证能在空库中恢复。已有库如果仅通过环境变量配置了模型，升级后需要在「管理 → 模型与跨库依赖」确认目标，详情见[升级与健康检查](docs/nas.md#升级与健康检查)。

## 开发与回归

```sh
cargo build --locked
cargo test --locked
# 安装完整测试依赖后运行
bash scripts/regression.sh
```

普通测试会跳过专用数据库用例。[完整回归准备](docs/personal.md#完整隔离回归)包含文件转换、浏览器、MCP、模型失败、权限、检索和备份恢复。测试使用合成资料和独立数据库，避免对日常资料运行单项写入脚本。

[个人版运行指南](docs/personal.md) · [Probe 与 Lab 隔离实验](docs/experiments.md) · [环境变量](.env.example) · [技术设计](docs/architecture.md) · [数据库设计](docs/database.md) · [开发清单](docs/tasks.md)
