# OrderedStore 實驗：樹莓派操作手冊

## 0. 一次性準備
```
sudo apt install -y build-essential git cmake g++ libfuse3-dev fuse3
curl --proto '=https' -sSf https://sh.rustup.rs | sh -s -- -y && . ~/.cargo/env
cd orderedstore && cargo build --release && cargo test     # RQ1：trybuild 編譯期測試
sudo bash scripts/install_pi.sh
```
**請先備份 SD 卡映像。**

## 1. RQ1 編譯期拒絕
`cargo test --test typestate`：9 個錯誤寫法應全部編譯失敗、3 個應編譯成功
（其中 `limitation_drop_without_finishing` 展示 affine type 的限制）。
錯誤訊息存在 `tests/compile_fail/*.stderr`，可直接引用進論文表格。

## 2. kill -9（約 5 分鐘）
`sudo bash scripts/killtest.sh 200 > kill.csv && python3 scripts/analyze.py kill.csv`

## 3. LazyFS 系統化注入
```
git clone https://github.com/dsrhaslab/lazyfs.git ~/lazyfs
cd ~/lazyfs/libs/libpcache && ./build.sh && cd ~/lazyfs/lazyfs && ./build.sh
echo user_allow_other | sudo tee -a /etc/fuse.conf
cd ~/orderedstore && sudo LAZYFS_DIR=~/lazyfs ./scripts/lazyfs_mutation.sh 20 > lazyfs.csv
python3 scripts/analyze.py lazyfs.csv --by point
```
注意：LazyFS 只快取「檔案資料」，rename 等中繼資料會立即寫到底層，
因此「少 fsync 目錄」（b2、m3）預期在 LazyFS 下抓不到，要靠 sysrq 實驗。這本身就是一個發現。

## 4. sysrq 模擬斷電迴圈（整晚）
```
sudo systemctl enable --now osx-crashloop     # 會立刻開始反覆 panic/重開機（每輪約 40 秒）
# 停止：ssh 進去在 15 秒內 sudo touch /var/lib/osx/STOP，或把 SD 卡插到電腦在 boot 分割區建立 STOP_CRASHLOOP
sudo systemctl disable osx-crashloop
python3 scripts/analyze.py /var/lib/osx/results.csv --by tag
```
第二晚（noauto_da_alloc）：在 /etc/fstab 根目錄選項加上 `noauto_da_alloc`、
把 service 內 `TAG=noauto`，並清掉 `/var/lib/osx/cycle` 與 results.csv（先備份）後重開。

## 5. RQ3 效能
`sudo bash scripts/bench.sh > bench.csv`（不要和 crashloop 同時跑）
