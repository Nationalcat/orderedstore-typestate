//! 實驗驅動程式。
//!
//!   osx list
//!   osx setup  <data_dir> <ack_dir>                       清空並建立初始狀態（v0 / 空紀錄）
//!   osx run    <data_dir> <ack_dir> [--only v1,v2] [--interval-ms N] [--batch N] [--secs N]
//!   osx check  <data_dir> <ack_dir> [--cycle ID]           輸出 CSV 到 stdout
//!   osx bench  <variant> <dir> [--n N] [--batch N] [--dev mmcblk0] [--size BYTES]
//!
//! ack 檔：每次「應用程式認為完成」後，把序號追加到 <ack_dir>/<variant>.ack 並 fsync。
//! ack_dir 應放在不受注入影響的位置（LazyFS 實驗時放在 LazyFS 掛載點之外）。

use orderedstore::variants::{self, ConfigState, Kind, VARIANTS};
use orderedstore::{fsync_dir, recover};
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const CONFIG_SIZE: usize = 4096;
const PAYLOAD: &[u8] = b"ts=1733500000,temp=24.7,humid=61.2,dev=dht22";

fn usage() -> ! {
    eprintln!("usage: osx list | setup D A | run D A [opts] | check D A [--cycle ID] | bench V D [opts]");
    std::process::exit(2)
}

fn opt<T: std::str::FromStr>(args: &[String], name: &str, default: T) -> T {
    args.windows(2)
        .find(|w| w[0] == name)
        .and_then(|w| w[1].parse().ok())
        .unwrap_or(default)
}

fn selected(args: &[String]) -> Vec<&'static variants::Variant> {
    let only: String = opt(args, "--only", String::new());
    VARIANTS
        .iter()
        .filter(|v| only.is_empty() || only.split(',').any(|o| o == v.name))
        .collect()
}

fn vdir(data: &Path, v: &str) -> PathBuf {
    data.join(v)
}
fn config_path(data: &Path, v: &str) -> PathBuf {
    vdir(data, v).join("config.txt")
}
fn log_path(data: &Path, v: &str) -> PathBuf {
    vdir(data, v).join("sensor.log")
}
fn ack_path(ack: &Path, v: &str) -> PathBuf {
    ack.join(format!("{v}.ack"))
}

struct Ack {
    f: fs::File,
}
impl Ack {
    fn open(p: &Path) -> io::Result<Self> {
        Ok(Ack { f: OpenOptions::new().create(true).append(true).open(p)? })
    }
    fn ack(&mut self, seq: u64) -> io::Result<()> {
        writeln!(self.f, "{seq}")?;
        self.f.sync_data()
    }
}

fn last_ack(p: &Path) -> u64 {
    fs::read_to_string(p)
        .ok()
        .and_then(|s| s.lines().filter_map(|l| l.trim().parse::<u64>().ok()).last())
        .unwrap_or(0)
}

fn reset_dir(d: &Path) -> io::Result<()> {
    if d.exists() {
        fs::remove_dir_all(d)?;
    }
    fs::create_dir_all(d)?;
    fsync_dir(d)?;
    if let Some(p) = d.parent() {
        fsync_dir(p)?;
    }
    Ok(())
}

fn setup(data: &Path, ack: &Path, vs: &[&variants::Variant]) -> io::Result<()> {
    fs::create_dir_all(data)?;
    fs::create_dir_all(ack)?;
    for v in vs {
        reset_dir(&vdir(data, v.name))?;
        let _ = fs::remove_file(ack_path(ack, v.name));
        match v.kind {
            // 初始版本一律用正確流程寫入，確保「檔案不見」只可能來自被測寫法。
            Kind::Config => {
                let _ = orderedstore::atomic_update(&config_path(data, v.name), &variants::make_config(0, CONFIG_SIZE))?;
            }
            Kind::Log => {
                let _ = variants::log_open(v.name, &log_path(data, v.name))?;
            }
        }
        let mut a = Ack::open(&ack_path(ack, v.name))?;
        a.ack(0)?;
    }
    fsync_dir(ack)?;
    fsync_dir(data)?;
    Ok(())
}

fn run(data: &Path, ack: &Path, vs: &[&'static variants::Variant], interval_ms: u64, batch: u64, secs: u64) {
    let stop = Arc::new(AtomicBool::new(false));
    let mut hs = Vec::new();
    for &v in vs {
        let (data, ack, stop) = (data.to_path_buf(), ack.to_path_buf(), stop.clone());
        hs.push(std::thread::spawn(move || -> io::Result<()> {
            let mut a = Ack::open(&ack_path(&ack, v.name))?;
            let mut seq = last_ack(&ack_path(&ack, v.name));
            match v.kind {
                Kind::Config => {
                    let p = config_path(&data, v.name);
                    while !stop.load(Ordering::Relaxed) {
                        seq += 1;
                        variants::config_update(v.name, &p, &variants::make_config(seq, CONFIG_SIZE))?;
                        a.ack(seq)?;
                        std::thread::sleep(Duration::from_millis(interval_ms));
                    }
                }
                Kind::Log => {
                    let mut h = variants::log_open(v.name, &log_path(&data, v.name))?;
                    while !stop.load(Ordering::Relaxed) {
                        variants::log_append_batch(v.name, &mut h, seq + 1, batch, PAYLOAD)?;
                        seq += batch;
                        a.ack(seq)?;
                        std::thread::sleep(Duration::from_millis(interval_ms));
                    }
                }
            }
            Ok(())
        }));
    }
    println!("READY");
    io::stdout().flush().ok();
    if secs > 0 {
        std::thread::sleep(Duration::from_secs(secs));
        stop.store(true, Ordering::Relaxed);
    }
    for (h, v) in hs.into_iter().zip(vs) {
        if let Ok(Err(e)) = h.join() {
            eprintln!("{}: {e}", v.name);
        }
    }
}

fn check(data: &Path, ack: &Path, vs: &[&variants::Variant], cycle: &str) {
    println!("cycle,variant,kind,status,acked,observed,lost_acked,bad_records,detail");
    for v in vs {
        let acked = last_ack(&ack_path(ack, v.name));
        match v.kind {
            Kind::Config => {
                let st = variants::parse_config(&config_path(data, v.name));
                let (status, observed) = match st {
                    ConfigState::Missing => ("CORRUPT_MISSING", String::new()),
                    ConfigState::Empty => ("CORRUPT_EMPTY", String::new()),
                    ConfigState::Corrupt => ("CORRUPT_GARBAGE", String::new()),
                    ConfigState::Valid(x) if x < acked => ("ROLLBACK", x.to_string()),
                    ConfigState::Valid(x) => ("OK", x.to_string()),
                };
                let lost = if status == "OK" { 0 } else { 1 };
                println!("{cycle},{},config,{status},{acked},{observed},{lost},0,", v.name);
            }
            Kind::Log => {
                let p = log_path(data, v.name);
                match recover(&p) {
                    Ok(r) => {
                        let max = r.seqs.last().copied().unwrap_or(0);
                        let lost = acked.saturating_sub(max);
                        let status = if r.committed_damaged {
                            "DAMAGED_COMMITTED"
                        } else if lost > 0 {
                            "LOST_ACKED"
                        } else {
                            "OK"
                        };
                        println!(
                            "{cycle},{},log,{status},{acked},{max},{lost},{},tail={}",
                            v.name, r.bad_records, r.discarded_tail
                        );
                    }
                    Err(e) => println!("{cycle},{},log,ERROR,{acked},,,,{e}", v.name),
                }
            }
        }
    }
}

fn read_sectors_written(dev: &str) -> Option<u64> {
    let s = fs::read_to_string("/proc/diskstats").ok()?;
    s.lines().find_map(|l| {
        let f: Vec<&str> = l.split_whitespace().collect();
        (f.get(2) == Some(&dev)).then(|| f.get(9)?.parse().ok()).flatten()
    })
}

fn bench(variant: &str, dir: &Path, n: u64, batch: u64, dev: &str, size: usize) -> io::Result<()> {
    let v = variants::find(variant).unwrap_or_else(|| usage());
    reset_dir(dir)?;
    // 先把背景髒頁刷掉，讓 diskstats 差值只反映本次量測
    unsafe_sync();
    let s0 = read_sectors_written(dev);
    let mut lat = Vec::with_capacity(n as usize);
    let t0 = Instant::now();
    match v.kind {
        Kind::Config => {
            let p = dir.join("config.txt");
            for i in 1..=n {
                let data = variants::make_config(i, size);
                let t = Instant::now();
                variants::config_update(variant, &p, &data)?;
                lat.push(t.elapsed());
            }
        }
        Kind::Log => {
            let mut h = variants::log_open(variant, &dir.join("sensor.log"))?;
            let mut seq = 0;
            while seq < n {
                let t = Instant::now();
                variants::log_append_batch(variant, &mut h, seq + 1, batch, PAYLOAD)?;
                lat.push(t.elapsed());
                seq += batch;
            }
        }
    }
    let total = t0.elapsed();
    unsafe_sync();
    let s1 = read_sectors_written(dev);
    lat.sort();
    let pct = |p: f64| lat[((lat.len() as f64 - 1.0) * p) as usize].as_secs_f64() * 1e3;
    let records = if v.kind == Kind::Log { (lat.len() as u64) * batch } else { lat.len() as u64 };
    let written = match (s0, s1) {
        (Some(a), Some(b)) => ((b - a) * 512).to_string(),
        _ => "NA".into(),
    };
    println!("variant,n,batch,p50_ms,p99_ms,max_ms,ops_per_s,records_per_s,device_bytes_written");
    println!(
        "{variant},{n},{batch},{:.3},{:.3},{:.3},{:.1},{:.1},{written}",
        pct(0.5),
        pct(0.99),
        lat.last().unwrap().as_secs_f64() * 1e3,
        lat.len() as f64 / total.as_secs_f64(),
        records as f64 / total.as_secs_f64()
    );
    Ok(())
}

fn unsafe_sync() {
    let _ = std::process::Command::new("sync").status();
}

fn main() -> io::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = args.first().map(String::as_str).unwrap_or_else(|| usage());
    match cmd {
        "list" => {
            println!("variant,kind,steps,desc");
            for v in VARIANTS {
                println!("{},{:?},{},{}", v.name, v.kind, v.steps, v.desc);
            }
        }
        "setup" | "run" | "check" => {
            if args.len() < 3 {
                usage()
            }
            let (data, ack) = (PathBuf::from(&args[1]), PathBuf::from(&args[2]));
            let vs = selected(&args);
            match cmd {
                "setup" => setup(&data, &ack, &vs)?,
                "run" => run(&data, &ack, &vs, opt(&args, "--interval-ms", 50), opt(&args, "--batch", 1), opt(&args, "--secs", 0)),
                _ => check(&data, &ack, &vs, &opt(&args, "--cycle", String::from("0"))),
            }
        }
        "bench" => {
            if args.len() < 3 {
                usage()
            }
            bench(
                &args[1],
                Path::new(&args[2]),
                opt(&args, "--n", 1000),
                opt(&args, "--batch", 1),
                &opt(&args, "--dev", String::from("mmcblk0")),
                opt(&args, "--size", CONFIG_SIZE),
            )?;
        }
        _ => usage(),
    }
    Ok(())
}
