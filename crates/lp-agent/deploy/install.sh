#!/bin/sh
set -eu

SERVER=""
CODE=""
CA_CERT=""
ALLOW_INSECURE_LAN=0
SELECT_ALL=0
SELECT_KEYS=""
DESELECT_KEYS=""
REPLACE_SELECTION=0
ADD_WIFI_SSID=""
ADD_WIFI_MODEL=""
STOP_SERVICE=0

err() {
    printf '%s\n' "$1" >&2
}

usage() {
    cat <<'EOF'
用法：
  curl -fsSL <平台地址>/agent/install.sh | sudo sh -s -- --server <平台地址> --code <配对码> [--select-all | --select <[传输:]设备键>] [--deselect <[传输:]设备键>] [--replace-selection] [--add-wifi-ssid <无线名称> [--add-wifi-model <机型>]] [--stop-service]
EOF
}

while [ "$#" -gt 0 ]; do
    case "$1" in
        --server)
            [ "$#" -ge 2 ] || { err "缺少平台地址"; exit 2; }
            SERVER="$2"
            shift 2
            ;;
        --server=*)
            SERVER="${1#--server=}"
            shift
            ;;
        --code)
            [ "$#" -ge 2 ] || { err "缺少配对码"; exit 2; }
            CODE="$2"
            shift 2
            ;;
        --code=*)
            CODE="${1#--code=}"
            shift
            ;;
        --ca-cert)
            [ "$#" -ge 2 ] || { err "缺少证书路径"; exit 2; }
            CA_CERT="$2"
            shift 2
            ;;
        --ca-cert=*)
            CA_CERT="${1#--ca-cert=}"
            shift
            ;;
        --allow-insecure-lan)
            ALLOW_INSECURE_LAN=1
            shift
            ;;
        --select-all)
            SELECT_ALL=1
            shift
            ;;
        --select)
            [ "$#" -ge 2 ] || { err "缺少设备键参数"; exit 2; }
            if [ -n "$SELECT_KEYS" ]; then
                SELECT_KEYS="${SELECT_KEYS},$2"
            else
                SELECT_KEYS="$2"
            fi
            shift 2
            ;;
        --select=*)
            val="${1#--select=}"
            [ -n "$val" ] || { err "缺少设备键参数"; exit 2; }
            if [ -n "$SELECT_KEYS" ]; then
                SELECT_KEYS="${SELECT_KEYS},$val"
            else
                SELECT_KEYS="$val"
            fi
            shift
            ;;
        --deselect)
            [ "$#" -ge 2 ] || { err "缺少取消选择设备键参数"; exit 2; }
            if [ -n "$DESELECT_KEYS" ]; then
                DESELECT_KEYS="${DESELECT_KEYS},$2"
            else
                DESELECT_KEYS="$2"
            fi
            shift 2
            ;;
        --deselect=*)
            val="${1#--deselect=}"
            [ -n "$val" ] || { err "缺少取消选择设备键参数"; exit 2; }
            if [ -n "$DESELECT_KEYS" ]; then
                DESELECT_KEYS="${DESELECT_KEYS},$val"
            else
                DESELECT_KEYS="$val"
            fi
            shift
            ;;
        --replace-selection)
            REPLACE_SELECTION=1
            shift
            ;;
        --add-wifi-ssid)
            [ "$#" -ge 2 ] || { err "缺少无线名称"; exit 2; }
            ADD_WIFI_SSID="$2"
            shift 2
            ;;
        --add-wifi-ssid=*)
            ADD_WIFI_SSID="${1#--add-wifi-ssid=}"
            [ -n "$ADD_WIFI_SSID" ] || { err "缺少无线名称"; exit 2; }
            shift
            ;;
        --add-wifi-model)
            [ "$#" -ge 2 ] || { err "缺少机型名称"; exit 2; }
            ADD_WIFI_MODEL="$2"
            shift 2
            ;;
        --add-wifi-model=*)
            ADD_WIFI_MODEL="${1#--add-wifi-model=}"
            [ -n "$ADD_WIFI_MODEL" ] || { err "缺少机型名称"; exit 2; }
            shift
            ;;
        --stop-service)
            STOP_SERVICE=1
            shift
            ;;
        -h|--help)
            usage
            exit 0
            ;;
        *)
            err "未知参数"
            exit 2
            ;;
    esac
done

[ -n "$SERVER" ] || { err "请指定平台地址"; exit 2; }
[ -n "$CODE" ] || { err "请指定配对码"; exit 2; }
if [ "$SELECT_ALL" -eq 1 ] && [ -n "$SELECT_KEYS" ]; then
    err "--select-all 与 --select 不能同时使用"
    exit 2
fi
if [ "$REPLACE_SELECTION" -eq 1 ] && [ "$SELECT_ALL" -eq 0 ] && [ -z "$SELECT_KEYS" ] && [ -z "$ADD_WIFI_SSID" ]; then
    err "--replace-selection 需配合 --select、--select-all 或 --add-wifi-ssid 使用"
    exit 2
fi
if [ -n "$ADD_WIFI_MODEL" ] && [ -z "$ADD_WIFI_SSID" ]; then
    err "--add-wifi-model 需配合 --add-wifi-ssid 使用"
    exit 2
fi

if [ "$(id -u)" -ne 0 ]; then
    err "请使用管理员权限运行"
    exit 1
fi

OS="$(uname -s)"
if [ "$OS" != "Linux" ]; then
    err "仅支持 Linux 系统"
    exit 1
fi

ARCH="$(uname -m)"
case "$ARCH" in
    x86_64|amd64)
        BIN_NAME="lp-agent-linux-x86_64"
        ;;
    aarch64|arm64)
        BIN_NAME="lp-agent-linux-aarch64"
        ;;
    *)
        err "不支持当前 CPU 架构（仅支持 x86_64 与 aarch64）"
        exit 1
        ;;
esac

# Strip trailing slashes from server origin.
while [ "${SERVER%/}" != "$SERVER" ]; do
    SERVER="${SERVER%/}"
done

TMP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/lp-agent-install.XXXXXX")"
cleanup() {
    [ -n "${TMP_DIR:-}" ] && rm -rf "$TMP_DIR"
}
trap cleanup EXIT HUP INT TERM

download_file() {
    url="$1"
    dest="$2"
    if command -v curl >/dev/null 2>&1; then
        if [ -n "$CA_CERT" ]; then
            curl -fsSL --connect-timeout 15 --max-time 300 --cacert "$CA_CERT" -o "$dest" "$url"
        else
            curl -fsSL --connect-timeout 15 --max-time 300 -o "$dest" "$url"
        fi
    elif command -v wget >/dev/null 2>&1; then
        if [ -n "$CA_CERT" ]; then
            wget -q -T 30 --ca-certificate="$CA_CERT" -O "$dest" "$url"
        else
            wget -q -T 30 -O "$dest" "$url"
        fi
    else
        err "未找到 curl 或 wget，无法下载"
        exit 1
    fi
}

compute_sha256() {
    file="$1"
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$file" | awk '{print tolower($1)}'
    elif command -v shasum >/dev/null 2>&1; then
        shasum -a 256 "$file" | awk '{print tolower($1)}'
    elif command -v openssl >/dev/null 2>&1; then
        openssl dgst -sha256 "$file" | awk '{print tolower($NF)}'
    else
        err "未找到 SHA-256 校验工具"
        exit 1
    fi
}

BIN_PATH="$TMP_DIR/$BIN_NAME"
SUMS_PATH="$TMP_DIR/SHA256SUMS"

printf '正在下载代理程序...\n'
download_file "$SERVER/agent/download/$BIN_NAME" "$BIN_PATH" || {
    err "下载代理程序失败"
    exit 1
}
download_file "$SERVER/agent/download/SHA256SUMS" "$SUMS_PATH" || {
    err "下载校验清单失败"
    exit 1
}

EXPECTED_HASH="$(awk -v target="$BIN_NAME" '
    {
        gsub(/\r$/, "", $0)
        if (NF >= 2) {
            name = $2
            sub(/^\*/, "", name)
            if (name == target) {
                print tolower($1)
                exit 0
            }
        }
    }
' "$SUMS_PATH")"

case "$EXPECTED_HASH" in
    *[!0-9a-f]*|"")
        err "校验清单中缺少对应文件哈希"
        exit 1
        ;;
esac
if [ "${#EXPECTED_HASH}" -ne 64 ]; then
    err "校验清单哈希格式无效"
    exit 1
fi

ACTUAL_HASH="$(compute_sha256 "$BIN_PATH")"
if [ "$ACTUAL_HASH" != "$EXPECTED_HASH" ]; then
    err "文件校验失败"
    exit 1
fi

chmod 0755 "$BIN_PATH"

set -- setup --server "$SERVER"
if [ -n "$CA_CERT" ]; then
    set -- "$@" --ca-cert "$CA_CERT"
fi
if [ "$ALLOW_INSECURE_LAN" -eq 1 ]; then
    set -- "$@" --allow-insecure-lan
fi
if [ "$SELECT_ALL" -eq 1 ]; then
    set -- "$@" --select-all
elif [ -n "$SELECT_KEYS" ]; then
    set -- "$@" --select "$SELECT_KEYS"
fi
if [ -n "$DESELECT_KEYS" ]; then
    set -- "$@" --deselect "$DESELECT_KEYS"
fi
if [ "$REPLACE_SELECTION" -eq 1 ]; then
    set -- "$@" --replace-selection
fi
if [ -n "$ADD_WIFI_SSID" ]; then
    set -- "$@" --add-wifi-ssid "$ADD_WIFI_SSID"
fi
if [ -n "$ADD_WIFI_MODEL" ]; then
    set -- "$@" --add-wifi-model "$ADD_WIFI_MODEL"
fi
if [ "$STOP_SERVICE" -eq 1 ]; then
    set -- "$@" --stop-service
fi

# Pass pair code via environment variable so it is never echoed or exposed in child argv.
# When piped from curl/wget (`! -t 0`), attach `/dev/tty` if available so interactive setup works.
if [ "$SELECT_ALL" -eq 0 ] && [ -z "$SELECT_KEYS" ] && [ -z "$DESELECT_KEYS" ] && [ -z "$ADD_WIFI_SSID" ] && [ ! -t 0 ] && (exec < /dev/tty) 2>/dev/null; then
    LP_AGENT_PAIR_CODE="$CODE" "$BIN_PATH" "$@" < /dev/tty
else
    LP_AGENT_PAIR_CODE="$CODE" "$BIN_PATH" "$@"
fi
