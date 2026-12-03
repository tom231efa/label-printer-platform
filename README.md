# 标签打印机管理平台

基于 Rust（Axum + SQLite）后端与中文 Web 界面的标签打印机管理平台（当前版本 `0.5.0-beta.1`，MIT 许可证）。平台支持通过局域网直连标签打印机，也支持在连接打印机的 Linux / Windows 主机上运行轻量级代理（`lp-agent`）接入 USB、经典蓝牙、低功耗蓝牙（BLE）与无线直连打印机，提供设备发现与状态同步、黑白、黑红与彩色在线标签编辑、Excel/CSV 数据合并、多段流水号、打印池、任务队列与异常人工核对。

> **免责与商标声明**：本项目为独立社区开源项目，与 Brother Industries, Ltd.（兄弟工业株式会社）、Seiko Epson Corporation（精工爱普生株式会社）及其关联公司无任何隶属、授权、赞助或合作关系。文中提及的 Brother、P-touch、QL、TD、RJ、TJ、VC-500W、DK、TZe、Epson、LabelWorks、K-Sun 及各机型名称均为其各自权利人的商标或注册商标，仅用于说明兼容性。

## 支持机型与连接方式

机型表共收录 **167** 款原生支持机型（Brother 137 款、Epson 30 款），以及任意标准 IPP / IPPS 与 RAW TCP 网络打印机。登录后可在“设备 → 机型表”查看全部机型、连接方式与耗材范围（也可直接调用 `GET /api/models` 查询）。

> **实机验证说明**：目前**已在真机完成局域网状态读取与实际出纸验证的机型只有 2 款：Brother `PT-P950NW` 与 Epson `LW-Z5000`**。其余 **165** 款原生机型均依据公开规格与官方软件行为实现、尚未经过真机测试，界面中标为“待验证”；欢迎社区协助验证并反馈（步骤见 [公测说明](docs/beta-testing.md)）。

| 品牌与系列 | 原生机型数 | 局域网直连 | 代理（USB / 经典蓝牙 / 低功耗蓝牙 / 无线直连） | 色彩能力与验证状态 |
| --- | :---: | :---: | --- | --- |
| Brother PT（P-touch） | 32 | 9 款 | USB 28 款；经典蓝牙 11 款；低功耗蓝牙 2 款；无线直连 7 款 | 黑白；仅 `PT-P950NW` 已实机验证，其余 31 款待验证 |
| Brother QL | 12 | 8 款 | USB 12 款；经典蓝牙 3 款；无线直连 4 款 | 黑白；`QL-800` / `QL-810W` / `QL-820NWB` 支持 62 mm 黑红；全部待验证 |
| Brother 新一代 QL | 6 | 3 款 | USB 6 款；经典蓝牙 2 款；无线直连 3 款 | 黑白；`QL-2110` / `QL-2140NW` / `QL-2150NWB` 支持 62 mm 黑红；全部待验证 |
| Brother TD / RJ 光栅系列 | 61 | 44 款（含 2 款需以太网底座） | USB 61 款；经典蓝牙 33 款；无线直连 25 款 | 黑白（支持标准纸张与自定义尺寸）；全部待验证 |
| Brother FBPL 系列（TD-4T / TJ / RJ） | 25 | 23 款 | USB 25 款；经典蓝牙 8 款（不支持无线直连） | 黑白（自由尺寸）；全部待验证 |
| Brother VC-500W | 1 | 1 款（Wi-Fi） | USB 1 款；无线直连 1 款 | 彩色 ZINK（CZ 9–50 mm 连续卷）；待验证 |
| Epson LabelWorks / K-Sun | 30 | 5 款 | USB 28 款；经典蓝牙 6 款；低功耗蓝牙 3 款；无线直连 5 款 | 黑白；仅 `LW-Z5000` 已实机验证，其余 29 款待验证 |
| 通用网络打印机 | — | 任意标准 IPP / IPPS、RAW TCP | — | IPP 提交 PDF/PNG/JPEG 并跟踪任务；RAW 原样发送已编码文件 |

- 汇总：原生机型中 **93** 款支持局域网直连，全部 **167** 款均支持通过代理接入（其中 161 款支持代理 USB、63 款支持代理经典蓝牙、5 款支持代理低功耗蓝牙、45 款支持代理无线直连，详见 [无线直连使用说明](docs/wireless-direct.md)）；低功耗蓝牙覆盖 `PT-P320BT`、`PT-N25BT`、`LW-C630`、`LW-Z730`、`LW-C650`（全部待实机验证，同时支持经典蓝牙的双模机型仍优先经经典蓝牙 / USB / 局域网接入）。

## 快速上手（Docker Compose）

需要一台能路由到打印机所在局域网的 Linux 主机，已安装 Docker 与 Docker Compose。命令中的花括号替换为实际值：

```bash
cd '{源码所在目录}'
sudo bash scripts/Initialize-Docker.sh
docker compose config --quiet
docker compose up -d --build
docker compose ps
```

- **获取访问密钥**：`scripts/Initialize-Docker.sh` 仅在缺失时生成 96 位十六进制管理员密钥并保存至 `.secrets/admin-token`（属主 UID/GID `10001`、权限 `0400`，不会输出到终端）。登录前运行以下命令读取并复制：
  ```bash
  sudo cat .secrets/admin-token
  ```
- **打开页面**：默认 `compose.yaml` 仅监听宿主机回环地址 `127.0.0.1:8080`，在该主机的浏览器打开 `http://127.0.0.1:8080` 并粘贴访问密钥登录。
- **网络路由**：直连局域网打印机时，容器须能路由到打印机网段（Brother / Epson 原生端口为 `9100`，Epson 同时需要同一 IPv4 的 TCP 与 UDP `9100` 可达；Brother 还可能访问 SNMP `161` 与管理页 `80`/`443`；IPP 为 `631`）。无需 `host` 网络模式。

### HTTP 与 HTTPS 访问方式

未配置 `LP_PUBLIC_ORIGIN` 时，浏览器默认只能在回环地址（`http://127.0.0.1` 或 `http://localhost`）登录；直接打开 `http://{主机地址}:8080` 会在登录时被拒绝。跨设备访问由部署者根据网络环境自行选择：

1. **HTTPS 入口（推荐，公网部署必选）**：使用 [compose.public.yaml](compose.public.yaml) 通过内置 Caddy 反向代理提供 HTTPS（详见 [容器部署说明](docs/public-deployment.md)）；有域名时自动申请证书，无域名时可直接以局域网 IP 签发内部证书（需同时设置 `LP_PUBLIC_ORIGIN` 与 `LP_GATEWAY_DEFAULT_SNI`）。也可在已有同机 HTTPS 反向代理后沿用 `compose.yaml` 并传入 `LP_PUBLIC_ORIGIN`。
2. **SSH 端口转发**：在操作电脑执行：
   ```bash
   ssh -L 8080:127.0.0.1:8080 {用户名}@{主机地址}
   ```
   保持连接后在本机浏览器打开 `http://127.0.0.1:8080`。
3. **内网明文 HTTP（仅限可信内网）**：在源码目录创建 `.env`（切勿提交到 Git）写入以下两行，然后执行 `docker compose up -d`：
   ```text
   LP_BIND=0.0.0.0:8080
   LP_ALLOW_HTTP_LOGIN=1
   ```
   > **安全风险提示**：启用明文 HTTP 后，访问密钥、登录会话、代理长连接（含无线直连配置时下发的密码）与标签内容均以明文在网络中传输，无法防范同网段窃听或中间人篡改。**切勿将未启用 HTTPS 的端口暴露到公网或不可信网络。**

### 升级与数据备份

- SQLite 数据库与单实例锁保存于 Docker 命名卷 `platform-data`（容器内 `/data/platform.db`）；`compose.public.yaml` 另使用 `gateway-data` 保存 TLS 证书。同一个数据库只允许一个服务实例。
- **升级**：更新代码后直接执行 `docker compose up -d --build`（或 `-f compose.public.yaml`），保留既有数据卷，**切勿使用 `docker compose down -v`**。服务内置数据库结构版本检查（当前为版本 `10`），启动时会自动从旧版升级，但拒绝打开更高版本的数据库。
- **备份与回滚**：公测期间数据结构可能继续演进，升级前请先停止写入并完整备份数据库及其 WAL 文件：
  ```bash
  docker compose stop platform
  docker run --rm -v label-printer-platform_platform-data:/data:ro -v '{本地备份目录}':/backup debian:bookworm-slim \
    sh -c 'cp -a /data/platform.db* /backup/'
  docker compose start platform
  ```
  如需回滚到旧版本镜像，请同时恢复对应的升级前数据库备份。

## 代理（USB、经典蓝牙、低功耗蓝牙与无线直连）

没有网口或希望就近连接 USB、经典蓝牙、低功耗蓝牙（BLE）或无线直连打印机的设备，可通过代理（`lp-agent`）接入。代理运行在连接打印机的电脑上，主动与平台建立长连接（平台无需能访问该电脑）。Docker 镜像已内置三平台静态可执行文件与安装脚本（位于容器内 `/opt/lp-agent/`）。

在平台“设备”页点“新增代理”可生成 10 分钟有效的一次性配对码与一键安装命令（下述 `{平台地址}` 须为代理主机可访问的平台源地址，如 `https://labels.example.com` 或内网 `http://{平台IP}:8080`）：

### Linux（`x86_64` / `aarch64`）

- **要求**：支持 `systemd` 与 `udev` 的 64 位 Linux（`x86_64` 或 `aarch64`）、root / `sudo` 权限、`curl` 或 `wget`、`sha256sum`（或 `shasum` / `openssl`）。使用经典蓝牙或低功耗蓝牙需系统已运行 BlueZ（`bluetoothd`），并在系统蓝牙设置中**提前手动配对**打印机（代理不会自动弹出配对请求或连接未配对设备）；使用无线直连需电脑通过**有线网络**连接平台与上网、系统已运行 **NetworkManager** 且另有一块独立无线网卡（纯无线上网的电脑会自动关闭无线直连）。
- **安装与引导配置**：
  ```bash
  curl -fsSL '{平台地址}/agent/install.sh' | sudo sh -s -- --server '{平台地址}' --code '{配对码}'
  ```
  下载校验通过后会自动进入交互式配置引导（`lp-agent setup`），检查可用接入方式并列出搜索到的设备，由用户选择要上报给平台的打印机（无线直连设备可就地输入密码，不回显、仅存本机，也可输入 `n` 按无线名称添加改名或未扫描到的直连打印机）后自动安装并启动后台服务；之后可随时运行 `sudo lp-agent setup` 调整所选设备而无需重新配对（服务运行中会先确认并等在途打印结束后暂停，清单会保留离线已选设备，直接回车保持现状）。脚本自动化安装时可追加 `--select-all`、`--select '{[传输:]设备键}'`（默认增量追加，可配 `--replace-selection` / `--deselect '{[传输:]设备键}'`，跨传输同键设备支持 `usb:`/`bt_classic:`/`ble:`/`wifi_direct:` 前缀）、`--add-wifi-ssid` / `--add-wifi-model`（密码经环境变量 `LP_AGENT_WIFI_PASSWORD` 传入）或 `--stop-service`；使用自签或内网 CA 证书时追加 `--ca-cert '{证书路径}'`；若平台使用非私有网段地址且确需明文 HTTP（例如 VPN 内网），追加 `--allow-insecure-lan`。
- **安装位置与权限**：程序安装至 `/usr/local/bin/lp-agent`，状态、设备选择（`selected_devices.json`）与轮转日志保存于 `/var/lib/lp-agent/`（权限 `0700`），写入 `lp-agent.service`、`lp-agent-uninstall.path/.service`、`/etc/udev/rules.d/70-lp-agent.rules`、`/etc/dbus-1/system.d/lp-agent-bluetooth.conf` 与 `/etc/polkit-1/rules.d/50-lp-agent-networkmanager.rules`，以低权限账号 `lp-agent`（`lp` 组，存在 `bluetooth` 组时附加加入）开机自启。
- **日志与卸载**：
  - 查看日志：`sudo lp-agent logs --lines 200` 或 `journalctl -u lp-agent -n 200`
  - 卸载：在平台网页代理菜单点击“卸载”（等待当前打印完成后自动清理），或本机执行 `sudo /usr/local/bin/lp-agent uninstall`。
- **已知限制**：`aarch64` 运行态、真实 `systemd`/`udev` 宿主机安装与真实 USB / 经典蓝牙 / 低功耗蓝牙 / 无线直连打印尚未在实机验证；无 `systemd` 的系统不支持一键服务安装（可用 `lp-agent setup --no-service` 配对选设备后以 `lp-agent run` 运行）；未运行 NetworkManager 或纯无线上网的系统不开放无线直连。

### Windows（64 位 Windows 10 / 11）

- **要求**：64 位 Windows（`x86_64`）、以**管理员身份**打开 Windows PowerShell 5.1 或 PowerShell 7。USB 直接使用系统自带打印支持驱动（无需更换驱动）；经典蓝牙与低功耗蓝牙均需先在 Windows 蓝牙设置中完成配对（经典蓝牙另需确认串口服务 SPP 已就绪，代理不会自动触发系统配对弹窗）；无线直连需电脑通过**有线网络**连接平台与上网且另有一块独立无线网卡（纯无线上网会自动关闭无线直连）。
- **安装与引导配置**：
  ```powershell
  powershell -NoProfile -ExecutionPolicy Bypass -Command "& ([scriptblock]::Create((irm '{平台地址}/agent/install.ps1'))) -Server '{平台地址}' -Code '{配对码}'"
  ```
  下载校验通过后自动进入交互式配置引导（`lp-agent.exe setup`），按提示选择要上报的设备并安装启动服务；后续可随时在管理员 PowerShell 运行 `& 'C:\Program Files\lp-agent\lp-agent.exe' setup` 调整所选设备而无需重新配对（服务运行中会先确认并等在途打印完成后暂停，默认保留离线已选设备，可按 `n` 按无线名称添加直连打印机）。自动化安装可追加 `-SelectAll` 或 `-Select '{设备键}'`（两者互斥，默认增量追加，可配 `-ReplaceSelection` / `-Deselect`）、`-AddWifiSsid '{无线名称}'` / `-AddWifiModel '{机型}'`（密码经环境变量 `LP_AGENT_WIFI_PASSWORD` 传入）或 `-StopService`；自定义 CA 证书或允许非私有网段明文 HTTP 可追加 `-CaCert '{证书路径}'` 或 `-AllowInsecureLan`。
- **安装位置与权限**：程序安装至 `C:\Program Files\lp-agent\lp-agent.exe`，凭据、设备选择（`selected_devices.json`）与日志保存于 `C:\ProgramData\lp-agent\`（仅 `SYSTEM` 与 `Administrators` 可读写），注册为开机自启的原生 Windows 服务 `lp-agent`。
- **日志与卸载**：
  - 查看日志：`& 'C:\Program Files\lp-agent\lp-agent.exe' logs --lines 200`
  - 卸载：在平台网页代理菜单点击“卸载”，或在管理员 PowerShell 执行 `& 'C:\Program Files\lp-agent\lp-agent.exe' uninstall`。远程自卸载会注销服务并清空安装与状态目录，被系统锁定的旧 `.exe` 会移至 `%SystemRoot%\Temp\lp-agent-removed-*.exe` 并在下次重启时自动删除（卸载后可立即重装）。
- **已知限制**：可执行文件暂未做代码签名，可能触发 Windows SmartScreen 或安全软件拦截；Windows 服务（Session 0）访问经典蓝牙与低功耗蓝牙在不同系统版本上可能受系统策略限制且尚未实机验证（如遇 Session 0 拦截，可在登录用户会话中以同一 `--state-dir "$env:LOCALAPPDATA\lp-agent"` 先执行 `setup --no-service` 再执行 `run`）；真实 USB / 经典蓝牙 / 低功耗蓝牙 / 无线直连打印尚未实机验证。

### macOS

- **当前暂不支持 macOS 代理**（`lp-agent` 仅在 macOS 保持可编译，USB、经典蓝牙、低功耗蓝牙、无线直连与后台服务安装均未实现，镜像内也不分发 macOS 代理程序）。macOS 可直接通过浏览器使用平台，并打印至局域网直连打印机。

### 无线直连

支持无线直连的打印机（共 45 款，覆盖 Brother PT / QL / 新一代 QL / TD / RJ / VC-500W 与 Epson LabelWorks / K-Sun）会自带无线网络，由 Windows 或 Linux（需 NetworkManager）代理代为连接并打印。代理电脑必须通过**有线网络**连接平台与上网，并另有一块空闲的独立物理无线网卡；**仅靠无线上网（纯无线，不论无线网卡数量）或无法确认联网方式时，代理会自动关闭无线直连路径**。完整机型清单、引导选择步骤、Windows 位置权限与 Linux 授权说明见 [无线直连使用说明](docs/wireless-direct.md)。

### 代理通信与安全边界

- 代理默认允许 `https://`，以及指向回环、RFC 1918 私有网段、RFC 4193 IPv6 ULA 或链路本地地址的 `http://`；指向公网或 CGNAT（`100.64.0.0/10`）的明文 `http://` 默认拒绝（除非显式传入 `--allow-insecure-lan`）。任何时候均不提供跳过 TLS 证书校验的开关。
- 同一台设备同时具备多条代理通道时，优先使用 **USB > 经典蓝牙 > 无线直连 > 低功耗蓝牙**，离线时自动切换（打印过程中不切换）；经典蓝牙与低功耗蓝牙均支持状态同步与打印，不开放 Epson 送带与设备设置写入，无线直连支持上述操作。无线直连密码仅保存在代理电脑的状态目录中，平台不保存。
- **运行参数与并发上限覆盖**（优先级：命令行 > 环境变量 > 状态目录 `config.json`）：默认总并发 `8`、USB 不限、经典蓝牙每适配器 `1`（Windows 整体保守为 `1`）、低功耗蓝牙 `1`、无线直连按可用独立无线网卡数各 `1`。`lp-agent run` 支持 `--max-concurrent-total` / `--max-concurrent-usb` / `--max-concurrent-bt` / `--max-concurrent-ble` / `--max-concurrent-wifi`（正整数 `1–1024` 或 `unlimited`），对应环境变量 `LP_AGENT_MAX_CONCURRENT_TOTAL` / `_USB` / `_BT` / `_BLE` / `_WIFI` 与 `config.json` 键 `max_concurrent_total` / `max_concurrent_usb` / `max_concurrent_bt` / `max_concurrent_ble` / `max_concurrent_wifi`（无线直连上限始终不超过实际可用独立无线网卡数）。无线直连另支持 `config.json` 键 `wifi_direct_interfaces`、`wifi_idle_timeout_secs`（30–600，默认 90）、`wifi_scan_interval_secs`（15–600，默认 60）及对应环境变量 `LP_AGENT_WIFI_DIRECT_INTERFACES`、`LP_AGENT_WIFI_IDLE_TIMEOUT_SECS`、`LP_AGENT_WIFI_SCAN_INTERVAL_SECS`。

## 环境变量一览

完整示例见 [.env.example](.env.example)。

| 环境变量 | 必填 / 默认值 | 说明 |
| --- | --- | --- |
| `LP_ADMIN_TOKEN_FILE` | **必填**（容器默认 `/run/secrets/admin_token`） | 管理员访问密钥文本文件路径，须为 32–256 位可见 ASCII 字符，无默认值 |
| `LP_LISTEN` | 默认 `127.0.0.1:8080`（容器默认 `0.0.0.0:8080`） | HTTP 监听地址与端口 |
| `LP_DATABASE` | 默认 `work/platform.db`（容器默认 `/data/platform.db`） | SQLite 数据库文件路径，同目录生成 `.lock` 单实例锁 |
| `LP_WORKERS` | 默认 `4`（范围 `1–16`） | 并发打印工作协程数；同一目标设备始终串行 |
| `LP_PUBLIC_ORIGIN` | 可选（`compose.public.yaml` 必填） | 对外 HTTPS 源地址（如 `https://labels.example.com`，不含路径、凭据、查询或片段） |
| `LP_TRUSTED_PROXIES` | 可选（默认留空；`compose.public.yaml` 默认 `private_ranges`） | 受信任反向代理 IP/CIDR 列表（逗号分隔，支持 `private_ranges`）；仅连接对端命中时读取 `X-Forwarded-For` 用于登录限流 |
| `LP_ALLOWED_PORTS` | 可选（默认留空） | 额外放行的打印/管理端口，逗号分隔单端口或范围（如 `9101-9103,8631`）；默认仅放行 `9100`、`631`、`80`、`443`（Epson 原生固定 `9100`） |
| `LP_JOB_PAYLOAD_RETENTION_DAYS` | 默认 `30`（范围 `0–36500`，`0` 关闭） | 已结束且无需人工处理的任务载荷保留天数；未结束与待核对任务永不清理 |
| `LP_AUDIT_RETENTION_DAYS` | 默认 `180`（范围 `0–36500`，`0` 关闭） | 审计记录保留天数 |
| `LP_FONT_MAX_COUNT` | 默认 `200`（正整数） | 平台字体库可保存的字体文件数量上限 |
| `LP_FONT_MAX_TOTAL_MB` | 默认 `1024`（单位 MB，正整数） | 平台字体库总容量上限（默认 1 GB；单文件固定上限 15 MB） |
| `LP_ALLOW_LOOPBACK` | 可选（默认关闭，设为 `1` 开启） | 仅本地模拟测试用，允许设备地址指向回环 IP（链路本地与云元数据地址始终拒绝） |
| `LP_ALLOW_HTTP_LOGIN` | 可选（默认关闭，设为 `1` 开启） | 允许跨主机经明文 HTTP 登录（仅限可信内网） |
| `LP_AGENT_DIST_DIR` | 默认 `/opt/lp-agent` | 代理安装脚本、可执行文件与 `SHA256SUMS` 所在目录（Docker 镜像自动内置） |
| `LP_BIND` | 仅 `compose.yaml`，默认 `127.0.0.1:8080` | 宿主机发布监听地址与端口 |
| `LP_GATEWAY_DEFAULT_SNI` | 仅 `compose.public.yaml`，默认 `localhost` | 当 `LP_PUBLIC_ORIGIN` 为局域网 IP 时须设为同一 IP |

## 非容器运行

### Linux

需安装与 `Cargo.toml` 兼容的 Rust 工具链（`rust-version = "1.89"`）；若需同时内置统一编辑器前端，还需 Node.js（`>= 22.12.0`）与 `pnpm@12.23.0`：

```bash
pnpm --dir frontend/color-editor install --frozen-lockfile --ignore-scripts
pnpm --dir frontend/color-editor run build
export LP_REQUIRE_COLOR_EDITOR=1
export LP_ADMIN_TOKEN_FILE='{管理员密钥文件路径}'
cargo run --locked --release
```

未构建统一编辑器前端且未设置 `LP_REQUIRE_COLOR_EDITOR=1` 时，服务仍可启动（编辑页显示占位提示）。如使用代理一键安装，请另外设置 `LP_AGENT_DIST_DIR` 指向包含三平台代理文件、`SHA256SUMS` 与安装脚本的目录。

### Windows（PowerShell 7）

在项目根目录运行：

```powershell
./scripts/Start-Local.ps1
```

脚本会在缺失时生成 `.secrets/admin-token` 并运行 `cargo run --locked`，访问 `http://127.0.0.1:8080`。不要将 `.secrets/` 提交到 Git 或发送给他人。

## 主要功能

- **设备管理与查找**：按指定私有网段只读发现局域网打印机（SNMP 打印机 MIB + Epson 型号查询 + mDNS，单次最多 1024 个地址）、代理发现并管理 USB / 经典蓝牙 / 低功耗蓝牙 / 无线直连设备；每 15 秒自动同步设备状态与耗材（无线直连未关联时不主动切网）；支持 Epson 送带/送带裁切与 LW-Z5000 / LW-Z5010 机身设置读写（半切深度、自动关机）、新一代 QL 取消复位、Brother 精简模式（Editor Lite）自动切换。
- **统一标签编辑器**：在单一编辑入口同时支持黑白、62 mm 黑红与彩色三种模式，并按所选设备色彩能力自动联动与安全降级。支持文字（文本框方式、9 种 1 位黑白效果（含“无”）、竖排与弧形排字）、日期时间、形状、图片（裁剪、去纯色背景、滤镜与 5 种黑白转换算法）、表格（独立框线与单元格条码/图片/日期）、**27** 种一维/GS1 DataBar/二维条码、**30** 种标签版式向导（覆盖常规、线缆/配电、自覆膜、热缩管、PVC 套管、模切旗帜、圆形/椭圆/光盘、腕带、折叠价签、眼镜标签、自失效标签与文件夹索引等专用耗材与异形版式）、图层编组树、160 枚原创符号、40 枚原创贴纸、12 款纹理、32 款装饰边框与 **64** 套原创模板，支持导入 Brother `.lbx` 与 Epson `.leb`/`.lea` 工程文件以及 PNG / PDF / JSON 导出。
- **数据合并与流水号**：支持导入 XLSX、XLSM、XLS、XLSB、ODS、CSV、TSV、TXT，提供条件过滤、联合字段、三级排序、记录标记、多段流水号、底部可折叠数据栏及 CSV / XLSX 导出。
- **打印调度与任务安全**：Brother PT 与 Epson 支持跨品牌匹配、多机打印池与按份/按张分配；所有设备共用幂等键、目标指纹校验与单设备串行锁；断连、超时、RAW 或异常退出时任务进入“待核对”并阻塞同设备后续派发直至人工核对，绝不自动重发。
- **认证与限速**：浏览器使用 8 小时 HttpOnly 会话 Cookie（HTTPS 下带 `Secure` 与 `__Host-` 前缀）+ 同源 Origin + `X-CSRF-Token`；API 调用支持 `Authorization: Bearer {管理员访问密钥}`；登录与 Bearer 校验受单来源 10 次/分钟、全局 30 次/分钟硬上限限速。

## 已知限制

- 单一管理员工作空间，暂不提供多用户、角色或租户隔离。
- 暂不支持 macOS 代理；不支持固件升级、设备网络参数写入、脱机模板传输、实时数据库直连或 Excel 公式计算。
- Brother 机身设置（长度/切边微调等）暂不支持远程读写；清洁带、模板带等非打印耗材与不兼容带盒拒绝打印；支持 RFID 的 Brother FBPL 机型当前仅校验耗材约束，暂不开放芯片写码。
- 官方工程文件导入仅限只读解析为平台文档，不回写 `.lbx`/`.leb`/`.lea`，暂不支持 `.lbl` 与 `.dt3`。
- Brother QL / 新一代 QL / TD-RJ / FBPL / VC-500W 暂不参与多机打印池自动分配，支持单机打印与断切续打。

## 开发与检查

在 Linux 下运行全量检查（前端依赖与架构检查、TypeScript 类型检查、Biome、Vitest、前端构建、第三方许可证一致性检查、`cargo fmt`、`cargo clippy`、`cargo test`、原生前端语法与回归测试、公开内容检查、800 行代码上限检查）：

```bash
export CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0
bash scripts/check.sh
```

Windows PowerShell 7 下可运行 `./scripts/Check.ps1`。

## 文档索引

- [无线直连使用说明](docs/wireless-direct.md)：无线直连的硬件前提、支持机型、操作步骤与排查指引
- [公测说明](docs/beta-testing.md)：公测验证步骤、已知未验证项与问题反馈指引
- [容器部署说明](docs/public-deployment.md)：`compose.public.yaml`、Caddy HTTPS、局域网自签证书与镜像摘要维护
- [更新记录](CHANGELOG.md)：各版本功能变动历史
- [第三方组件许可证](THIRD-PARTY-LICENSES.md)：全部 Rust 与前端运行时组件许可证及随附说明

## 字体与版权说明

- 统一标签编辑器支持**平台字体库**（上传 `TTF` / `OTF` / `WOFF` / `WOFF2`，单文件上限 15 MB，随 SQLite 数据库持久化并在跨浏览器、跨电脑间共享、按需加载）与浏览器**本机已安装字体**（支持一键上传到平台字体库）。
- **字体文件版权由用户自行负责**：本仓库与发行镜像不随附、不分发任何第三方商业或开源字体文件；用户上传至平台的字体文件须由用户自行确认合法授权并承担相应版权责任。

## 许可证

本项目以 [MIT 许可证](LICENSE) 发布。所含第三方开源组件及许可证声明见 [THIRD-PARTY-LICENSES.md](THIRD-PARTY-LICENSES.md)。
