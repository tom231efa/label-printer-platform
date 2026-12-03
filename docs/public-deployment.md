# 容器化部署与 HTTPS 入口说明

本项目提供两套 Docker Compose 配置：

- [compose.yaml](../compose.yaml)：仅运行平台服务，默认绑定宿主机回环 `127.0.0.1:8080`（可配合 SSH 端口转发、已有反向代理，或在可信内网通过 `.env` 自行开启明文 HTTP）。
- [compose.public.yaml](../compose.public.yaml)：使用官方 Caddy 反向代理提供 HTTPS 入口，仅对外发布宿主机 `80` / `443` 端口，Rust 后端 `8080` 仅在容器网络内部访问。

两套配置均已包含完整网页前端（含统一标签编辑器）以及容器内 `/opt/lp-agent/` 代理静态分发文件（Linux `x86_64` / `aarch64`、Windows `x86_64` 与一键安装脚本）。

## 登录、会话与访问控制

- 使用管理员访问密钥登录，服务端签发 8 小时随机会话：HTTPS 下使用 `__Host-lp_session` Cookie（`Secure`、`HttpOnly`、`SameSite=Strict`、`Path=/`、不设 `Domain`）；刷新页面可恢复会话，访问密钥不写入浏览器存储。退出或服务重启会立即撤销会话。当前为单一管理员工作空间，尚无多用户或角色隔离。
- 所有写操作同时校验请求 `Origin` 与 `X-CSRF-Token`。站点源由 `LP_PUBLIC_ORIGIN` 明确指定，仅接受不含路径、凭据、查询参数或片段的 `https://` 地址，不信任客户端转发的 `Host`。未配置 `LP_PUBLIC_ORIGIN` 时，默认仅允许浏览器在回环地址登录（除非在可信内网显式设置 `LP_ALLOW_HTTP_LOGIN=1`）。
- 登录与 `Authorization: Bearer` 验证共用硬上限失败限速（单来源 IP 每分钟最多 10 次、全实例每分钟最多 30 次），触限后在 60 秒窗口内直接返回 `429` 与 `Retry-After`；活跃会话最多 128 个。默认忽略转发头，仅当连接对端命中 `LP_TRUSTED_PROXIES` 时才按 `X-Forwarded-For` 取真实来源 IP；`compose.public.yaml` 已默认设为 `private_ranges` 并由 Caddy 覆写该请求头（复用外部反向代理时需在代理侧覆写 `X-Forwarded-For` 并设置对应的 `LP_TRUSTED_PROXIES`）。
- 在线草稿独立保存于 SQLite（带 revision 冲突保护；仅在保存失败或会话过期时于浏览器本地暂存未保存备份以供恢复，同步后自动清除），正式模板、数据集与打印任务独立存储。

## HTTPS 部署步骤（`compose.public.yaml`）

准备一台能路由到打印机网段的 Linux 主机，已安装 Docker 与 Docker Compose，且 `80` / `443` 端口空闲。以下花括号内容请替换为实际值：

### 1. 有公网域名

将域名 DNS 指向该主机，并确保 `80` / `443` 可被外部访问以完成 ACME 自动签发：

```bash
cd '{项目源码的实际目录}'
sudo bash scripts/Initialize-Docker.sh
export LP_PUBLIC_ORIGIN='https://{实际公网域名}'
docker compose -f compose.public.yaml config --quiet
docker compose -f compose.public.yaml up -d --build
docker compose -f compose.public.yaml ps
```

### 2. 无域名（局域网 IP 内部证书）

`LP_PUBLIC_ORIGIN` 也可以填写局域网 IP，此时 Caddy 使用内置内部 CA 签发自签证书（浏览器首次访问需手动确认受信任）。由于按 IP 访问时 TLS 客户端不发送 SNI，必须同时将 `LP_GATEWAY_DEFAULT_SNI` 设为同一 IP，否则 TLS 握手会失败：

```bash
cd '{项目源码的实际目录}'
sudo bash scripts/Initialize-Docker.sh
export LP_PUBLIC_ORIGIN='https://{主机局域网IP}'
export LP_GATEWAY_DEFAULT_SNI='{主机局域网IP}'
docker compose -f compose.public.yaml config --quiet
docker compose -f compose.public.yaml up -d --build
docker compose -f compose.public.yaml ps
```

> 使用局域网 IP 自签证书并部署代理（`lp-agent`）时，请从 `gateway-data` 导出 Caddy 根证书并在代理安装命令中传入 `--ca-cert` / `-CaCert`；代理不支持跳过 TLS 证书校验。

### 3. 复用已有 HTTPS 反向代理

如宿主机已有 Nginx / Caddy / Traefik 等 HTTPS 入口，可沿用 [compose.yaml](../compose.yaml)（默认仅监听 `127.0.0.1:8080`），在 `.env` 或环境中导出与外部入口完全一致的 `LP_PUBLIC_ORIGIN`，并将外部 HTTPS 流量（含 WebSocket 路径 `/api/agent/ws`）转发至 `http://127.0.0.1:8080`。

### 4. 可信内网明文 HTTP（风险提示）

HTTP 与 HTTPS 由部署者自行决定。若仅在完全可信的局域网内使用明文 HTTP，可沿用 `compose.yaml` 并在 `.env` 中写入：

```text
LP_BIND=0.0.0.0:8080
LP_ALLOW_HTTP_LOGIN=1
```

然后执行 `docker compose up -d`。**明文 HTTP 下访问密钥、会话 Cookie、代理通信（含无线直连配置时下发的密码）与标签内容均不加密，存在同网段窃听与篡改风险，严禁将其直接暴露到公网。**

## 密钥、持久化、升级与备份

- **访问密钥**：`scripts/Initialize-Docker.sh` 仅在 `.secrets/admin-token` 不存在时生成随机密钥，不向终端打印其值，并将权限设为 `0400`、属主设为容器用户 UID/GID `10001`。密钥通过 Docker Compose `secrets` 在运行时只读挂载到 `/run/secrets/admin_token`，绝不进入镜像或 Git 仓库。查看密钥运行 `sudo cat .secrets/admin-token`。
- **数据卷**：
  - `platform-data`：保存 SQLite 数据库（`/data/platform.db`，含模板、草稿、数据集、图片资产与平台字体库）、WAL 文件与单实例锁。同一个数据库只允许一个服务实例。
  - `gateway-data` / `gateway-config`（仅 `compose.public.yaml`）：保存 Caddy 自动申请或内部签发的 TLS 证书与私钥。
- **平台字体库与版权说明**：用户上传的字体文件（`TTF` / `OTF` / `WOFF` / `WOFF2`，单文件上限 15 MB）按内容去重保存于 `platform-data` 内的 SQLite 数据库，跨设备与跨浏览器共享，可通过 `LP_FONT_MAX_COUNT`（默认 `200`）与 `LP_FONT_MAX_TOTAL_MB`（默认 `1024`，即 1 GB）调整配额。本镜像与仓库不打包任何第三方字体文件，上传字体的版权与授权责任由用户自行承担。
- **升级**：执行 `docker compose -f compose.public.yaml up -d --build`（或 `compose.yaml`）原地更新，不要使用 `down -v` 删除数据卷。
- **备份**：备份前先停止平台容器以避免写入期 WAL 不一致，再复制 `platform.db` 及同目录 `platform.db-wal` / `platform.db-shm` 文件：
  ```bash
  docker compose -f compose.public.yaml stop platform
  docker run --rm -v label-printer-platform_platform-data:/data:ro -v '{本地备份目录}':/backup debian:bookworm-slim \
    sh -c 'cp -a /data/platform.db* /backup/'
  docker compose -f compose.public.yaml start platform
  ```
- **数据清理与网络目标约束**：默认拒绝回环、链路本地与云元数据地址，仅放行常见打印与管理端口（`9100`、`631`、`80`、`443`；Epson 原生固定 TCP/UDP `9100`）；如需连接非默认端口，通过 `LP_ALLOWED_PORTS` 显式放行。已结束任务载荷与审计日志默认分别保留 30 天和 180 天，可通过 `LP_JOB_PAYLOAD_RETENTION_DAYS` 与 `LP_AUDIT_RETENTION_DAYS` 调整或设为 `0` 关闭（完整说明见 [.env.example](../.env.example)）。

## 容器镜像摘要与更新

`Dockerfile`（`node:26-bookworm-slim`、`rust:1-bookworm`、`debian:bookworm-slim`）与 `compose.public.yaml`（`caddy:2-alpine`）均采用“标签 + 多架构 OCI 摘要（`@sha256:...`）”固定基础镜像，确保可复现构建。镜像内已将 `LICENSE`、`THIRD-PARTY-LICENSES.md` 与 `THIRD-PARTY-NOTICES.txt` 随附于 `/usr/share/doc/label-printer-platform/`。

为获取上游安全补丁，可定期刷新摘要：

1. 查询官方镜像最新多架构清单摘要（取顶部顶层 `Digest`，勿取单架构子清单摘要）：
   ```bash
   docker buildx imagetools inspect node:26-bookworm-slim
   docker buildx imagetools inspect rust:1-bookworm
   docker buildx imagetools inspect debian:bookworm-slim
   docker buildx imagetools inspect caddy:2-alpine
   ```
2. 更新 `Dockerfile` 的四处 `FROM` 行（`frontend-builder`、`agent-builder`、`builder` 与运行阶段）及 `compose.public.yaml` 的 `gateway.image` 行。
3. 验证构建上下文测试与 Compose 配置：
   ```bash
   cargo test --offline --test build_context
   docker compose config --quiet
   LP_PUBLIC_ORIGIN='https://labels.example.com' docker compose -f compose.public.yaml config --quiet
   ```

## 部署验证边界

已在 Linux Docker 环境完成多阶段 release 镜像构建（含统一编辑器前端与三平台代理二进制），并实测健康检查（`/healthz`）、登录鉴权、`/api/models`、非 root（UID `10001`）与只读根文件系统、以及 `compose.public.yaml` 静态校验。真实公网域名、DNS 解析与 ACME 自动证书签发需在目标公网环境部署时实际验证。
