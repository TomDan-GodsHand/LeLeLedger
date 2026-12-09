#!/bin/bash

INSTALL_DIR="/opt/leleledger"
SERVICE="leleledger.service"

echo "==> 停止并禁用服务..."
sudo systemctl stop leleledger 2>/dev/null || true
sudo systemctl disable leleledger 2>/dev/null || true

echo "==> 移除 systemd 服务文件..."
sudo rm -f "/usr/lib/systemd/system/${SERVICE}"
sudo systemctl daemon-reload

echo "==> 移除安装目录 ${INSTALL_DIR}..."
sudo rm -rf "${INSTALL_DIR}"

echo "==> 卸载完成（如需删除系统用户请手动执行: sudo userdel leleledger）"
