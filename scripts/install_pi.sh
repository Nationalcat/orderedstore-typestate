#!/usr/bin/env bash
# 在樹莓派上執行：sudo ./install_pi.sh   （需先在專案根目錄 cargo build --release）
set -eu
cd "$(dirname "$0")/.."
install -m755 target/release/osx /usr/local/bin/osx
install -m755 scripts/crashloop.sh /usr/local/bin/crashloop.sh
install -m644 scripts/osx-crashloop.service /etc/systemd/system/osx-crashloop.service
cat > /etc/sysctl.d/90-osx-crash.conf <<S
kernel.sysrq=1
kernel.panic=3
S
sysctl -p /etc/sysctl.d/90-osx-crash.conf
systemctl daemon-reload
echo "installed. 啟動迴圈：sudo systemctl enable --now osx-crashloop"
