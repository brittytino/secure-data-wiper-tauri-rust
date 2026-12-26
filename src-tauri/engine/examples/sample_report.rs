//! Prints the sample report used by the website's checker. It is signed with a
//! key made for this run only, and says in its own text that it is a sample.
use chrono::{TimeZone, Utc};
use lastwrite_engine::{cert, Drive, Job, Method, Outcome};

fn main() -> anyhow::Result<()> {
    let size_bytes = 2_000_398_934_016;
    let drive = Drive {
        path: "/dev/sda".into(),
        model: "Sample drive".into(),
        serial: "SAMPLE-0000".into(),
        size_bytes,
        bus: "sata".into(),
        media: "hdd".into(),
        ..Default::default()
    };
    let out = Outcome { bytes_written: size_bytes, bytes_verified: size_bytes, items: 1, ..Default::default() };
    let at = |h, m| Utc.with_ymd_and_hms(2026, 11, 14, h, m, 0).unwrap();
    let mut report = cert::build(&Job::Drive { drive, method: Method::Zero }, &out, at(8, 2), at(14, 31))?;
    report.id = "LW-SAMPLE-000000".into();
    report.computer = "sample".into();
    report.os = "Sample report, no drive was erased".into();
    let dir = tempfile::tempdir()?;
    let key = cert::load_key(&dir.path().join("key"))?;
    println!("{}", serde_json::to_string_pretty(&cert::sign(report, &key)?)?);
    Ok(())
}
