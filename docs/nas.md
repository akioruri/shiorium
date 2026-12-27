# NAS 部署

适用于有 SSH、Docker Compose v2 和 OpenSSL 的 Linux NAS。Compose 只启动应用，必须提供已有 PostgreSQL 的连接地址。镜像内置 LibreOffice 和 RapidOCR。建议用 x86_64 或 ARM64 设备，运行前先确认剩余磁盘和内存。

## 使用已有 PostgreSQL

只启动应用容器。在 NAS 创建权限为 600 的 `nas.env`，写入以下三行。将示例值替换成实际值，URL 中的用户名和密码需要按 URI 规则编码。已有个人版实例请沿用原设置加密密钥。

```dotenv
SHIORIUM_DATABASE_URL=postgresql://shiorium:密码@10.10.10.10:5432/shiorium
SHIORIUM_LOGIN_KEY=至少32位随机登录密钥
SHIORIUM_SETTINGS_KEY=独立的至少32位随机设置密钥
```

```sh
docker run -d --name shiorium --restart unless-stopped --init --stop-signal SIGINT -p 127.0.0.1:8787:8080 --env-file nas.env ghcr.io/owner/shiorium:latest
```

将 owner 替换成实际仓库所有者。数据库应为 Shiorium 专用，需支持 vector、pg_trgm 和表迁移。启动会自动执行迁移，仅在没有工作空间时初始化。连接失败会终止启动。此模式无需运行 Compose 初始化脚本。

Compose 也使用上面的 `nas.env`。如果文件不存在，`sh deploy/setup.sh` 会生成模板和随机密钥，缺少连接地址时会停止。补全地址后重新运行。旧版配置请将 NAS_LOGIN_KEY 和 NAS_SETTINGS_KEY 分别改名为 SHIORIUM_LOGIN_KEY 和 SHIORIUM_SETTINGS_KEY，保留原值，并用完整连接地址替换 NAS_DB_PASSWORD。旧数据库卷不会自动迁移。

## 可选的 Logto 登录

默认使用固定密钥。要启用 Logto，保留数据库 URL 和原设置加密密钥，在 Compose 的 `nas.env` 添加以下四项，或用容器的 `-e` 参数传入。可以移除 SHIORIUM_LOGIN_KEY。无需设置 SHIORIUM_MODE、挂载 JWKS 文件或覆盖容器入口。

```dotenv
SHIORIUM_ORIGIN=https://wiki.example.com
SHIORIUM_ISSUER=https://auth.example.com/oidc
SHIORIUM_WEB_CLIENT_ID=你的SPA应用ID
SHIORIUM_LOGTO_OWNER_ID=你的Logto用户ID
```

1. 在 Logto 创建 SPA，设置回调地址 `https://wiki.example.com/` 和 CORS 来源 `https://wiki.example.com`。应用 ID 是公开标识，无需客户端密钥。
2. 创建 API 资源 `https://wiki.example.com/mcp`。给所有者分配含 `knowledge:read` 和 `knowledge:write` 的角色。用该用户的 User ID（令牌中的 sub）配置所有者。改动这个值会转移本地个人空间的访问权。
3. 通过 HTTPS 反向代理将站点根路径转到 `127.0.0.1:8787`，保留 Host 和 Authorization。SHIORIUM_ORIGIN 不带尾斜杠，SHIORIUM_ISSUER 须精确匹配发现文档。容器和浏览器都需要能访问受信任的 Logto HTTPS 地址。
4. 重新创建应用容器后访问站点，点击「使用 Logto 登录」。Logto 模式下固定密钥失效。缺项或首次获取公钥失败会阻止启动。要恢复固定登录，先关闭外部反向代理，再移除这四项并设置 SHIORIUM_LOGIN_KEY。

同一内部绑定地址下，原固定登录的 owner 无需执行 SQL。服务优先匹配已有 Logto 身份，停用或暂停的账号仍无法访问。首次使用空库时自动建立个人空间。服务从发现文档读取同源 HTTPS jwks_uri，每 5 分钟刷新，遇到新 kid 时提前刷新，两次请求至少间隔 15 秒。缓存过期且刷新失败时拒绝登录，后台继续重试。

## 直接使用 GitHub 镜像

[Docker 工作流](../.github/workflows/docker.yml) 在推送到 main 时发布 `latest` 和 `sha-完整提交号`。推送 `v1.0.0` 这样的标签时发布对应版本和提交号，保留原有 latest。PR 只构建和测试。也可在 Actions → Docker 选择 main 手动运行。两种架构都经过 PostgreSQL、RapidOCR 和 Office 导入检索测试后才合并发布。仓库需要允许 Actions 使用两个 Linux 运行器和写入 Packages。

首次推送包含工作流和项目源码的提交后，等待 Actions 成功。在 NAS 同一项目目录放置 `compose.yaml` 和 `deploy/setup.sh` 两个文件，保留目录结构。将下方 owner 和 shiorium 换成实际的小写 GitHub 账号或组织名及仓库名。若镜像为私有，先运行 `docker login ghcr.io -u 你的GitHub用户名`，在密码提示中输入有 read:packages 权限的个人访问令牌。

```sh
sh deploy/setup.sh ghcr.io/owner/shiorium:latest
docker compose --env-file nas.env ps
grep '^SHIORIUM_LOGIN_KEY=' nas.env
```

脚本记住镜像地址。更新时在原目录执行 `sh deploy/setup.sh`，会重新拉取镜像并保留数据库和密钥。要固定版本，重新传入带版本标签的镜像地址。GitHub 发布不会主动重启 NAS 上的服务。

## 在 NAS 本地构建

需要完整源码及联网下载构建依赖。在未设置 SHIORIUM_IMAGE 的目录中，将部署包解压到固定目录，例如群晖的 `/volume1/docker/shiorium`，通过 SSH 进入该目录。

```sh
docker compose version
sh deploy/setup.sh
docker compose --env-file nas.env ps
grep '^SHIORIUM_LOGIN_KEY=' nas.env
```

## 通过固定密钥访问服务

应用健康检查通过后，在 Mac 终端运行以下命令。将用户名和地址换成自己的 NAS 登录信息。

```sh
ssh -N -L 8787:127.0.0.1:8787 用户名@NAS地址
```

保持连接，浏览器打开 http://127.0.0.1:8787/ ，输入 SHIORIUM_LOGIN_KEY 等号后的值。应用只映射到 NAS 本机。不要将固定密钥模式映射到公网。MCP 使用同一隧道的 `http://127.0.0.1:8787/mcp` 和 Bearer 凭据。首次登录可在系统设置的文档解析中执行本机自检，再试上传 Markdown。

## 升级与健康检查

1. 升级前导出专用库并试恢复到另一空库，另行保管原有 `SHIORIUM_SETTINGS_KEY`。首次启动会应用 0014–0017，保留已有修订、原件和索引。回滚时使用旧镜像与升级前的备份副本。
2. 通过系统设置保存的模型沿用数据库里记录的目标。仅用环境变量配置的旧别名没有可核对的历史地址，升级时暂停外发。逐库打开「管理 → 模型与跨库依赖」，核对服务地址、型号、向量维度和依赖库后保存，也可以关闭模型。更改目标或扩大范围会再次提示费用和外发范围。
3. `GET /livez` 检查进程，`GET /readyz` 在 2 秒内核对数据库、迁移版本与校验和、扩展、可用所有者及已保存连接的解密状态。成功返回 200，未就绪返回 503，均无正文。Compose 使用 `/readyz`。`/config` 只提供登录配置和请求限额，数据库离线时仍可读取。
4. 看到 503 时先检查数据库和迁移日志。若页面仍可登录，查看「系统设置」中的连接状态。凭据无法解密时先找回原密钥并重启。原绑定会保留，系统拒绝覆盖无法解密的配置。就绪检查不会联系外部模型、OCR 或 S3，实际连通性从系统设置单独测试。

在 `nas.env` 中可以设置[请求和转换限额](personal.md#资源限额)。调整后重新创建应用容器，例如 `docker compose --env-file nas.env up -d --no-build app`。确认可用临时空间覆盖两份并发转换和额外开销，反向代理也需允许相应的请求大小及转换时长。

## 维护

- 将 `nas.env` 单独安全备份。它包含登录密钥、设置加密密钥和数据库密码。更新时在原目录替换源码，再执行 `sh deploy/setup.sh`，保留目录名和密钥。
- 查看启动问题可运行 `docker compose --env-file nas.env logs --tail 80 app`。内存不足时用 `BUILD_JOBS=1 sh deploy/setup.sh`。模型下载受阻时可以用 `INSTALL_OCR=0 sh deploy/setup.sh`，随后在知识库选择仅原生解析。后续更新若仍需该选项可在 nas.env 中另起一行保存。
- 原件和版本保存在外部 PostgreSQL 中。升级前请在数据库端备份 shiorium 库。
- 停止服务用 `docker compose --env-file nas.env stop`，再次启动用 `docker compose --env-file nas.env start`。
