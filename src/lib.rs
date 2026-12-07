//! OrderedStore：以 typestate 在編譯期強制應用層的持久化順序。
//!
//! 兩個 API：
//! * 原子更新設定檔：`TempFile<Written> -> sync -> TempFile<Synced> -> rename_over
//!   -> TempFile<Renamed> -> sync_dir -> Durable`
//! * 附加式紀錄：`AppendLog::append -> Pending -> sync -> SyncedLog -> commit -> Durable`
//!
//! 只有走完整條狀態鏈才能拿到 `Durable`；`Durable` 沒有公開建構子。
//! 狀態型別是零大小的 `PhantomData`，執行期沒有額外成本。

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::marker::PhantomData;
use std::path::{Path, PathBuf};

pub mod crc32;
pub mod variants;

/// 狀態標記（零大小型別）。
pub mod state {
    pub struct Written;
    pub struct Synced;
    pub struct Renamed;
}
use state::*;

/// 「這筆資料已經持久化，可以對外宣稱完成」的證明。
/// 欄位私有，因此只能由本函式庫在正確順序走完後產生。
#[must_use = "Durable 是持久化完成的證明；忽略它通常代表流程沒有被檢查"]
#[derive(Debug)]
pub struct Durable {
    _private: (),
}

/// 暫存檔，型別參數 `S` 表示它目前的持久化狀態。
#[must_use = "TempFile 尚未完成持久化流程"]
pub struct TempFile<S> {
    file: File,
    tmp: PathBuf,
    target: PathBuf,
    _state: PhantomData<S>,
}

fn parent_dir(p: &Path) -> PathBuf {
    match p.parent() {
        Some(d) if !d.as_os_str().is_empty() => d.to_path_buf(),
        _ => PathBuf::from("."),
    }
}

/// fsync 一個目錄（讓 rename / create 這類目錄項目變更持久化）。
pub fn fsync_dir(dir: &Path) -> io::Result<()> {
    File::open(dir)?.sync_all()
}

impl TempFile<Written> {
    /// 在 `target` 同一目錄建立暫存檔並寫入全部內容。
    pub fn create(target: &Path, data: &[u8]) -> io::Result<Self> {
        let name = target
            .file_name()
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "target has no file name"))?;
        let mut tmp_name = name.to_os_string();
        tmp_name.push(format!(".tmp.{}", std::process::id()));
        let tmp = parent_dir(target).join(tmp_name);
        let mut file = OpenOptions::new().write(true).create(true).truncate(true).open(&tmp)?;
        file.write_all(data)?;
        Ok(TempFile { file, tmp, target: target.to_path_buf(), _state: PhantomData })
    }

    /// fsync 暫存檔的內容。
    pub fn sync(self) -> io::Result<TempFile<Synced>> {
        self.file.sync_all()?;
        Ok(TempFile { file: self.file, tmp: self.tmp, target: self.target, _state: PhantomData })
    }
}

impl TempFile<Synced> {
    /// 以 rename 原子地覆蓋目標檔。只有 `Synced` 狀態有這個方法。
    pub fn rename_over(self) -> io::Result<TempFile<Renamed>> {
        fs::rename(&self.tmp, &self.target)?;
        Ok(TempFile { file: self.file, tmp: self.tmp, target: self.target, _state: PhantomData })
    }
}

impl TempFile<Renamed> {
    /// fsync 父目錄，讓 rename 本身持久化，之後才回傳 `Durable`。
    pub fn sync_dir(self) -> io::Result<Durable> {
        fsync_dir(&parent_dir(&self.target))?;
        Ok(Durable { _private: () })
    }
}

/// 便利函式：一次走完設定檔原子更新的四個步驟。
pub fn atomic_update(target: &Path, data: &[u8]) -> io::Result<Durable> {
    TempFile::create(target, data)?.sync()?.rename_over()?.sync_dir()
}

// ---------------------------------------------------------------------------
// 附加式紀錄
// ---------------------------------------------------------------------------

/// 紀錄格式：`len:u32 | seq:u64 | crc32:u32 | payload[len]`（little endian），
/// crc 涵蓋 seq 與 payload。
pub const HEADER: usize = 4 + 8 + 4;

pub fn encode_record(seq: u64, payload: &[u8]) -> Vec<u8> {
    let mut crc_input = Vec::with_capacity(8 + payload.len());
    crc_input.extend_from_slice(&seq.to_le_bytes());
    crc_input.extend_from_slice(payload);
    let crc = crc32::crc32(&crc_input);
    let mut out = Vec::with_capacity(HEADER + payload.len());
    out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    out.extend_from_slice(&seq.to_le_bytes());
    out.extend_from_slice(&crc.to_le_bytes());
    out.extend_from_slice(payload);
    out
}

/// 解碼結果。
#[derive(Debug, Clone, PartialEq)]
pub enum Decoded {
    Ok { seq: u64, end: usize },
    /// 長度欄位超出檔尾（尾端被撕裂）
    Truncated,
    /// 長度完整但 CRC 不符（垃圾或撕裂寫入）
    BadCrc { end: usize },
}

pub fn decode_at(buf: &[u8], pos: usize) -> Decoded {
    if pos + HEADER > buf.len() {
        return Decoded::Truncated;
    }
    let len = u32::from_le_bytes(buf[pos..pos + 4].try_into().unwrap()) as usize;
    let seq = u64::from_le_bytes(buf[pos + 4..pos + 12].try_into().unwrap());
    let crc = u32::from_le_bytes(buf[pos + 12..pos + 16].try_into().unwrap());
    let end = pos + HEADER + len;
    if len > 1 << 20 || end > buf.len() {
        return Decoded::Truncated;
    }
    let mut crc_input = Vec::with_capacity(8 + len);
    crc_input.extend_from_slice(&seq.to_le_bytes());
    crc_input.extend_from_slice(&buf[pos + HEADER..end]);
    if crc32::crc32(&crc_input) == crc {
        Decoded::Ok { seq, end }
    } else {
        Decoded::BadCrc { end }
    }
}

/// 附加式紀錄檔，旁邊有一個「已確認位置」檔 `<log>.committed`（以原子更新維護）。
pub struct AppendLog {
    file: File,
    path: PathBuf,
    committed_path: PathBuf,
    end: u64,
}

/// 已寫入但尚未 fsync 的一批紀錄。持有 `&mut AppendLog`，因此在它結束前不能開始另一批。
#[must_use = "Pending 紀錄尚未 fsync，也尚未確認"]
pub struct Pending<'a> {
    log: &'a mut AppendLog,
}

/// 已 fsync、尚未更新確認位置的一批紀錄。
#[must_use = "SyncedLog 尚未 commit"]
pub struct SyncedLog<'a> {
    log: &'a mut AppendLog,
}

impl AppendLog {
    /// 開啟（或建立）紀錄檔。會先依「已確認位置」與 CRC 做復原，截掉尾端的撕裂紀錄。
    pub fn open(path: &Path) -> io::Result<Self> {
        let committed_path = committed_path_of(path);
        let existed = path.exists();
        let mut file = OpenOptions::new().read(true).write(true).create(true).open(path)?;
        if !existed {
            file.sync_all()?;
            fsync_dir(&parent_dir(path))?;
        }
        let rec = recover(path)?;
        file.set_len(rec.valid_end)?;
        file.seek(SeekFrom::Start(rec.valid_end))?;
        Ok(AppendLog { file, path: path.to_path_buf(), committed_path, end: rec.valid_end })
    }

    /// 寫入一筆紀錄（尚未持久化）。
    pub fn append(&mut self, seq: u64, payload: &[u8]) -> io::Result<Pending<'_>> {
        let rec = encode_record(seq, payload);
        self.file.write_all(&rec)?;
        self.end += rec.len() as u64;
        Ok(Pending { log: self })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl<'a> Pending<'a> {
    /// group commit：在同一批內再加一筆。
    pub fn append(self, seq: u64, payload: &[u8]) -> io::Result<Pending<'a>> {
        let rec = encode_record(seq, payload);
        self.log.file.write_all(&rec)?;
        self.log.end += rec.len() as u64;
        Ok(self)
    }

    pub fn sync(self) -> io::Result<SyncedLog<'a>> {
        self.log.file.sync_data()?;
        Ok(SyncedLog { log: self.log })
    }
}

impl<'a> SyncedLog<'a> {
    /// 以原子更新把新的結尾位置寫進 `.committed`。只有 fsync 過的紀錄能被確認。
    pub fn commit(self) -> io::Result<Durable> {
        atomic_update(&self.log.committed_path, self.log.end.to_string().as_bytes())
    }
}

pub fn committed_path_of(log: &Path) -> PathBuf {
    let mut s = log.as_os_str().to_os_string();
    s.push(".committed");
    PathBuf::from(s)
}

/// 復原結果。
#[derive(Debug, Default, Clone)]
pub struct Recovery {
    /// 依序讀到的有效紀錄序號
    pub seqs: Vec<u64>,
    /// 有效資料的結尾
    pub valid_end: u64,
    /// `.committed` 記錄的位置（不存在則為 None）
    pub committed: Option<u64>,
    /// 在 committed 範圍內發現 CRC 錯誤或撕裂（OrderedStore 應永遠為 false）
    pub committed_damaged: bool,
    /// 尾端被丟棄的位元組數
    pub discarded_tail: u64,
    /// 發現的壞紀錄數
    pub bad_records: u64,
}

/// 讀取紀錄檔並驗證 CRC；遇到第一個壞紀錄就停止。
pub fn recover(path: &Path) -> io::Result<Recovery> {
    let mut buf = Vec::new();
    if let Ok(mut f) = File::open(path) {
        f.read_to_end(&mut buf)?;
    }
    let committed = fs::read_to_string(committed_path_of(path))
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok());
    let mut r = Recovery { committed, ..Default::default() };
    let mut pos = 0usize;
    loop {
        match decode_at(&buf, pos) {
            Decoded::Ok { seq, end } => {
                r.seqs.push(seq);
                pos = end;
            }
            Decoded::BadCrc { .. } => {
                r.bad_records += 1;
                break;
            }
            Decoded::Truncated => {
                if pos < buf.len() {
                    r.bad_records += 1;
                }
                break;
            }
        }
    }
    r.valid_end = pos as u64;
    r.discarded_tail = buf.len() as u64 - pos as u64;
    if let Some(c) = committed {
        if (pos as u64) < c {
            r.committed_damaged = true;
        }
    }
    Ok(r)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmpdir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("os-test-{}-{}", name, std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn atomic_update_replaces() {
        let d = tmpdir("cfg");
        let t = d.join("cfg.json");
        let _ = atomic_update(&t, b"v1").unwrap();
        let _ = atomic_update(&t, b"v2").unwrap();
        assert_eq!(fs::read(&t).unwrap(), b"v2");
        assert_eq!(fs::read_dir(&d).unwrap().count(), 1, "no temp files left");
    }

    #[test]
    fn log_roundtrip_and_torn_tail() {
        let d = tmpdir("log");
        let p = d.join("sensor.log");
        {
            let mut log = AppendLog::open(&p).unwrap();
            for i in 0..10u64 {
                let _ = log.append(i, b"t=25.0,h=60").unwrap().sync().unwrap().commit().unwrap();
            }
        }
        // 模擬撕裂的尾端
        let mut f = OpenOptions::new().append(true).open(&p).unwrap();
        f.write_all(&encode_record(10, b"partial")[..9]).unwrap();
        let r = recover(&p).unwrap();
        assert_eq!(r.seqs, (0..10).collect::<Vec<_>>());
        assert!(!r.committed_damaged);
        assert_eq!(r.discarded_tail, 9);
        let log = AppendLog::open(&p).unwrap();
        assert_eq!(fs::metadata(log.path()).unwrap().len(), r.valid_end);
    }
}
