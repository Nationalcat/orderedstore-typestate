//! 實驗用的各種寫法：基線、系統化變異（mutation）與 OrderedStore。
//!
//! 設定檔更新的正確四步驟記為 W(寫暫存檔) F(fsync 暫存檔) R(rename) D(fsync 目錄)。
//! 變異 = 刪除或對調其中的步驟。

use crate::{atomic_update, encode_record, fsync_dir, AppendLog};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Config,
    Log,
}

pub struct Variant {
    pub name: &'static str,
    pub kind: Kind,
    /// 步驟序列，論文表格用
    pub steps: &'static str,
    pub desc: &'static str,
}

pub const VARIANTS: &[Variant] = &[
    Variant { name: "b0_truncate", kind: Kind::Config, steps: "O_TRUNC+W", desc: "截斷舊檔直接覆寫，無 fsync" },
    Variant { name: "b1_no_fsync", kind: Kind::Config, steps: "W R", desc: "暫存檔+rename，完全沒有 fsync" },
    Variant { name: "m1_no_file_fsync", kind: Kind::Config, steps: "W R D", desc: "少了 fsync 暫存檔" },
    Variant { name: "b2_no_dir_fsync", kind: Kind::Config, steps: "W F R", desc: "少了 fsync 目錄" },
    Variant { name: "m2_rename_before_fsync", kind: Kind::Config, steps: "W R F D", desc: "rename 在 fsync 之前" },
    Variant { name: "m3_dirsync_before_rename", kind: Kind::Config, steps: "W F D R", desc: "fsync 目錄在 rename 之前" },
    Variant { name: "b3_manual", kind: Kind::Config, steps: "W F R D", desc: "人工依規則撰寫" },
    Variant { name: "b4_orderedstore", kind: Kind::Config, steps: "W F R D (typed)", desc: "OrderedStore" },
    Variant { name: "l0_no_fsync", kind: Kind::Log, steps: "A", desc: "append 後直接確認" },
    Variant { name: "lm_commit_before_fsync", kind: Kind::Log, steps: "A C S", desc: "先更新確認位置再 fsync 紀錄" },
    Variant { name: "l1_manual", kind: Kind::Log, steps: "A S C", desc: "人工依規則撰寫" },
    Variant { name: "l2_orderedstore", kind: Kind::Log, steps: "A S C (typed)", desc: "OrderedStore" },
];

pub fn find(name: &str) -> Option<&'static Variant> {
    VARIANTS.iter().find(|v| v.name == name)
}

fn tmp_of(target: &Path) -> PathBuf {
    let mut s = target.as_os_str().to_os_string();
    s.push(".tmp");
    PathBuf::from(s)
}

fn dir_of(target: &Path) -> PathBuf {
    target.parent().map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from("."))
}

/// 以指定寫法更新設定檔。回傳 Ok 代表「應用程式認為已完成」。
pub fn config_update(variant: &str, target: &Path, data: &[u8]) -> io::Result<()> {
    let tmp = tmp_of(target);
    let dir = dir_of(target);
    let write_tmp = || -> io::Result<File> {
        let mut f = OpenOptions::new().write(true).create(true).truncate(true).open(&tmp)?;
        f.write_all(data)?;
        Ok(f)
    };
    match variant {
        "b0_truncate" => {
            let mut f = OpenOptions::new().write(true).create(true).truncate(true).open(target)?;
            f.write_all(data)?;
        }
        "b1_no_fsync" => {
            let _f = write_tmp()?;
            fs::rename(&tmp, target)?;
        }
        "m1_no_file_fsync" => {
            let _f = write_tmp()?;
            fs::rename(&tmp, target)?;
            fsync_dir(&dir)?;
        }
        "b2_no_dir_fsync" => {
            let f = write_tmp()?;
            f.sync_all()?;
            fs::rename(&tmp, target)?;
        }
        "m2_rename_before_fsync" => {
            let f = write_tmp()?;
            fs::rename(&tmp, target)?;
            f.sync_all()?;
            fsync_dir(&dir)?;
        }
        "m3_dirsync_before_rename" => {
            let f = write_tmp()?;
            f.sync_all()?;
            fsync_dir(&dir)?;
            fs::rename(&tmp, target)?;
        }
        "b3_manual" => {
            let f = write_tmp()?;
            f.sync_all()?;
            fs::rename(&tmp, target)?;
            fsync_dir(&dir)?;
        }
        "b4_orderedstore" => {
            let _durable = atomic_update(target, data)?;
        }
        other => return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("unknown config variant {other}"))),
    }
    Ok(())
}

/// 手寫版本紀錄檔（變異用）：與 OrderedStore 同格式，但順序由呼叫端決定。
pub struct RawLog {
    file: File,
    path: PathBuf,
    end: u64,
}

impl RawLog {
    pub fn open(path: &Path) -> io::Result<Self> {
        let file = OpenOptions::new().create(true).append(true).open(path)?;
        file.sync_all()?;
        fsync_dir(&dir_of(path))?;
        let end = file.metadata()?.len();
        Ok(RawLog { file, path: path.to_path_buf(), end })
    }
    fn write(&mut self, seq: u64, payload: &[u8]) -> io::Result<()> {
        let rec = encode_record(seq, payload);
        self.file.write_all(&rec)?;
        self.end += rec.len() as u64;
        Ok(())
    }
    fn commit_manual(&self) -> io::Result<()> {
        let c = crate::committed_path_of(&self.path);
        config_update("b3_manual", &c, self.end.to_string().as_bytes())
    }
}

pub enum LogHandle {
    Raw(RawLog),
    Ordered(AppendLog),
}

pub fn log_open(variant: &str, path: &Path) -> io::Result<LogHandle> {
    Ok(match variant {
        "l2_orderedstore" => LogHandle::Ordered(AppendLog::open(path)?),
        _ => LogHandle::Raw(RawLog::open(path)?),
    })
}

/// 寫入一批紀錄（序號 first..first+n），回傳 Ok 代表應用程式認為這批已完成。
pub fn log_append_batch(variant: &str, h: &mut LogHandle, first: u64, n: u64, payload: &[u8]) -> io::Result<()> {
    match (variant, h) {
        ("l2_orderedstore", LogHandle::Ordered(log)) => {
            let mut p = log.append(first, payload)?;
            for s in first + 1..first + n {
                p = p.append(s, payload)?;
            }
            let _durable = p.sync()?.commit()?;
        }
        ("l0_no_fsync", LogHandle::Raw(r)) => {
            for s in first..first + n {
                r.write(s, payload)?;
            }
        }
        ("lm_commit_before_fsync", LogHandle::Raw(r)) => {
            for s in first..first + n {
                r.write(s, payload)?;
            }
            r.commit_manual()?;
            r.file.sync_data()?;
        }
        ("l1_manual", LogHandle::Raw(r)) => {
            for s in first..first + n {
                r.write(s, payload)?;
            }
            r.file.sync_data()?;
            r.commit_manual()?;
        }
        (other, _) => return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("bad log variant {other}"))),
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// 設定檔內容與驗證
// ---------------------------------------------------------------------------

/// 產生約 `size` bytes 的設定檔：`version=N\ncrc=XXXXXXXX\n<body>`，crc 涵蓋 body。
pub fn make_config(version: u64, size: usize) -> Vec<u8> {
    let mut body = format!("ssid=farm-gw-{version}\npsk=example\nsample_ms=1000\n").into_bytes();
    while body.len() < size.saturating_sub(32) {
        body.extend_from_slice(b"# padding padding padding padding\n");
    }
    let mut out = format!("version={version}\ncrc={:08x}\n", crate::crc32::crc32(&body)).into_bytes();
    out.extend_from_slice(&body);
    out
}

#[derive(Debug, PartialEq)]
pub enum ConfigState {
    Missing,
    Empty,
    /// 解析失敗或 CRC 不符（半寫、垃圾、全零）
    Corrupt,
    Valid(u64),
}

pub fn parse_config(path: &Path) -> ConfigState {
    let data = match fs::read(path) {
        Ok(d) => d,
        Err(_) => return ConfigState::Missing,
    };
    if data.is_empty() {
        return ConfigState::Empty;
    }
    let text = match std::str::from_utf8(&data) {
        Ok(t) => t,
        Err(_) => return ConfigState::Corrupt,
    };
    let mut lines = text.splitn(3, '\n');
    let v = lines.next().and_then(|l| l.strip_prefix("version=")).and_then(|s| s.parse::<u64>().ok());
    let c = lines.next().and_then(|l| l.strip_prefix("crc=")).and_then(|s| u32::from_str_radix(s, 16).ok());
    let body = lines.next();
    match (v, c, body) {
        (Some(v), Some(c), Some(b)) if crate::crc32::crc32(b.as_bytes()) == c => ConfigState::Valid(v),
        _ => ConfigState::Corrupt,
    }
}
