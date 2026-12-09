#!/bin/bash

REPO="TomDan-GodsHand/LeLeLedger"
INSTALL_DIR="/opt/leleledger"
SERVICE="leleledger.service"
BINARY="leleledger"
SCRIPT_VERSION=1

die() {
    echo "错误: $1" >&2
    exit 1
}

step() {
    echo "==> $1"
}

# ── 自更新 ──
SELF_URL="https://raw.githubusercontent.com/${REPO}/master/deploy/update.sh"
echo "==> 检查脚本自更新..."
REMOTE_VER=$(curl -sL --retry 2 --retry-delay 3 --connect-timeout 15 "$SELF_URL" 2>/dev/null | grep '^SCRIPT_VERSION=' | cut -d= -f2 || true)

if [ -z "$REMOTE_VER" ]; then
    echo "    警告: 无法连接到 GitHub 检查脚本更新，跳过"
elif [ "$REMOTE_VER" -gt "$SCRIPT_VERSION" ] 2>/dev/null; then
    SCRIPT_PATH=$(readlink -f "$0" 2>/dev/null || echo "$0")
    echo "==> update.sh 有新版本 ($SCRIPT_VERSION -> $REMOTE_VER)，正在更新..."
    if curl -L --retry 2 --retry-delay 3 --connect-timeout 30 "$SELF_URL" -o "$SCRIPT_PATH"; then
        chmod +x "$SCRIPT_PATH" && exec "$SCRIPT_PATH" "$@"
    fi
    echo "    警告: 脚本自更新下载失败，继续使用当前版本"
fi

# ── 检查最新版本（优先 302 重定向防 GitHub API 限流） ──
step "检查最新版本..."
EFFECTIVE_URL=$(curl -sLI --retry 2 --retry-delay 3 --connect-timeout 15 -o /dev/null -w '%{url_effective}' "https://github.com/${REPO}/releases/latest" 2>/dev/null || true)
case "$EFFECTIVE_URL" in
    */releases/tag/*)
        LATEST="${EFFECTIVE_URL##*/releases/tag/}"
        LATEST="${LATEST%%\?*}"
        LATEST="${LATEST%%#*}"
        ;;
    *)
        LATEST=""
        ;;
esac
if [ -z "$LATEST" ]; then
    LATEST=$(curl -sL --connect-timeout 15 "https://api.github.com/repos/${REPO}/releases/latest" 2>/dev/null | grep '"tag_name"' | head -1 | sed -E 's/.*"([^"]+)".*/\1/')
fi
if [ -z "$LATEST" ]; then
    die "无法获取最新版本号，请检查网络连接"
fi
echo "    最新版本: $LATEST"

VERSION_FILE="${INSTALL_DIR}/VERSION"
if [ -f "$VERSION_FILE" ]; then
    CURRENT=$(cat "$VERSION_FILE")
    if [ "$CURRENT" = "$LATEST" ]; then
        echo "    已是最新版本: $LATEST，无需更新"
        exit 0
    fi
    echo "    当前版本: $CURRENT -> 最新: $LATEST"
fi

# ── 下载发布包 ──
step "下载发布包..."
DOWNLOAD_URL="https://github.com/${REPO}/releases/latest/download/leleledger-${LATEST#v}-linux-x64.tar.gz"
curl -L --progress-bar --retry 3 --retry-delay 5 --retry-max-time 120 --connect-timeout 30 "$DOWNLOAD_URL" -o "/tmp/leleledger.tar.gz" || die "下载发布包失败 ($DOWNLOAD_URL)"

# ── 备份配置 ──
step "备份当前配置..."
if [ -f "${INSTALL_DIR}/.env" ]; then
    sudo cp "${INSTALL_DIR}/.env" "/tmp/leleledger.env.bak" || echo "    警告: 备份 .env 失败，继续..."
fi

# ── 停止服务 ──
step "停止服务..."
sudo systemctl stop leleledger 2>/dev/null || echo "    提示: 服务未运行或停止失败，继续..."

# ── 解压安装 ──
step "解压安装到 ${INSTALL_DIR}..."
sudo mkdir -p "${INSTALL_DIR}" || die "无法创建安装目录 ${INSTALL_DIR}"
sudo rm -rf "${INSTALL_DIR}/public"
sudo tar xzf "/tmp/leleledger.tar.gz" -C "${INSTALL_DIR}" || die "解压失败，可能下载的文件已损坏"

# ── 还原配置 ──
step "还原配置文件..."
if [ -f "/tmp/leleledger.env.bak" ]; then
    sudo cp "/tmp/leleledger.env.bak" "${INSTALL_DIR}/.env" || echo "    警告: 还原 .env 失败，继续..."
elif [ ! -f "${INSTALL_DIR}/.env" ] && [ -f "${INSTALL_DIR}/.env.example" ]; then
    sudo cp "${INSTALL_DIR}/.env.example" "${INSTALL_DIR}/.env"
fi

# ── 检查运行用户与权限 ──
step "检查运行用户与权限..."
id leleledger &>/dev/null || sudo useradd -r -s /usr/sbin/nologin leleledger || die "创建运行用户 leleledger 失败"
sudo chmod +x "${INSTALL_DIR}/${BINARY}" || die "设置可执行权限失败"
sudo chown -R leleledger:leleledger "${INSTALL_DIR}" || die "设置目录所有者失败"

# ── 数据库迁移 ──
step "更新数据库结构..."
sudo -u leleledger bash -c "cd ${INSTALL_DIR} && ./${BINARY} --migrate-only" || die "数据库迁移失败，请检查日志"

# ── 安装/重载 systemd 服务 ──
step "安装或重载 systemd 服务..."
if [ -f "${INSTALL_DIR}/${SERVICE}" ]; then
    sudo cp "${INSTALL_DIR}/${SERVICE}" /usr/lib/systemd/system/ || die "复制 systemd 服务文件失败"
    sudo systemctl daemon-reload || die "重载 systemd 失败"
    sudo systemctl enable leleledger >/dev/null 2>&1 || true
fi

# ── 启动服务 ──
step "启动服务..."
sudo systemctl start leleledger || die "启动服务失败，请运行 'sudo journalctl -u leleledger -n 50' 查看日志"

step "检查状态..."
sudo systemctl status leleledger --no-pager -l || echo "    警告: 获取服务状态失败"

step "更新版本记录..."
echo "$LATEST" | sudo tee "${INSTALL_DIR}/VERSION" > /dev/null || die "写入版本号失败"

rm -f "/tmp/leleledger.tar.gz" "/tmp/leleledger.env.bak"
echo "==> 更新完成: $LATEST"
