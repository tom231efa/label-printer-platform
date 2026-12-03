#!/usr/bin/env bash
set -euo pipefail
cd -- "$(dirname -- "$0")/.."
if [[ ${EUID} -ne 0 ]]; then
  printf '%s\n' '请以 root 或 sudo 运行此脚本，以设置容器 UID 10001 的只读密钥权限。' >&2
  exit 1
fi
command -v openssl >/dev/null || { printf '%s\n' '需要官方 OpenSSL 命令行工具。' >&2; exit 1; }
umask 077
mkdir -p .secrets
if [[ ! -e .secrets/admin-token ]]; then
  openssl rand -hex -out .secrets/admin-token 48
fi
chown 10001:10001 .secrets/admin-token
chmod 0400 .secrets/admin-token
printf '%s\n' '密钥已准备好；未输出密钥内容。启动：docker compose up -d --build'
