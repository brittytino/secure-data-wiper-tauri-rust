//! Signed erase reports. The signature shows that a report has not been edited
//! since the holder of the key made it. It cannot show more than that.

use crate::{Job, Method, Outcome};
use anyhow::{bail, Context, Result};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use chrono::{DateTime, SecondsFormat, Utc};
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::path::Path;

pub const FORMAT: &str = "lastwrite-report/1";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Report {
    pub format: String,
    pub id: String,
    pub app_version: String,
    /// "erased" or "incomplete"
    pub result: String,
    pub target: Target,
    pub method: String,
    pub standard: String,
    pub bytes_written: u64,
    pub bytes_verified: u64,
    pub mismatched_bytes: u64,
    pub unwritable_bytes: u64,
    pub items: u64,
    pub problems: Vec<String>,
    pub limits: Vec<String>,
    pub started_at: String,
    pub finished_at: String,
    pub duration_secs: u64,
    pub computer: String,
    pub os: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Target {
    /// "drive", "files" or "space"
    pub kind: String,
    pub name: String,
    pub serial: String,
    pub location: String,
    pub size_bytes: u64,
    pub bus: String,
    pub media: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Signed {
    pub report: Report,
    pub public_key: String,
    pub signature: String,
}

/// Keys sorted, no spaces. The website's checker builds the same bytes.
pub fn canonical(v: &Value) -> String {
    match v {
        Value::Object(m) => {
            let mut keys: Vec<_> = m.keys().collect();
            keys.sort();
            let body: Vec<_> =
                keys.iter().map(|k| format!("{}:{}", Value::from(k.as_str()), canonical(&m[*k]))).collect();
            format!("{{{}}}", body.join(","))
        }
        Value::Array(a) => format!("[{}]", a.iter().map(canonical).collect::<Vec<_>>().join(",")),
        v => v.to_string(),
    }
}

pub fn build(job: &Job, out: &Outcome, started: DateTime<Utc>, finished: DateTime<Utc>) -> Result<Report> {
    let (target, method, standard, limit) = match job {
        Job::Drive { drive: d, method } => (
            Target {
                kind: "drive".into(),
                name: d.model.clone(),
                serial: d.serial.clone(),
                location: d.path.clone(),
                size_bytes: d.size_bytes,
                bus: d.bus.clone(),
                media: d.media.clone(),
            },
            *method,
            "Overwrite and full read-back, as described for Clear in NIST SP 800-88",
            if d.media == "hdd" {
                "Sectors the drive retired before this erase cannot be reached by software."
            } else {
                "Flash storage keeps spare areas that software cannot address. They may hold old fragments."
            },
        ),
        // File names can be as private as the files, so only totals are kept
        Job::Files { method, .. } => (
            Target { kind: "files".into(), name: "Files and folders".into(), size_bytes: out.bytes_verified, ..Default::default() },
            *method,
            "File overwrite. Not a drive sanitization method",
            "Backups, snapshots, and older copies kept by an SSD or by the file system are not covered.",
        ),
        Job::Space { mount } => (
            Target { kind: "space".into(), name: "Free space".into(), location: mount.clone(), size_bytes: out.bytes_written, ..Default::default() },
            Method::Random,
            "Free-space fill. Not a drive sanitization method",
            "Written without a read-back. Existing files were not touched.",
        ),
    };
    let id: String = crate::raw::seed()?[..6].iter().map(|b| format!("{b:02X}")).collect();
    let stamp = |t: DateTime<Utc>| t.to_rfc3339_opts(SecondsFormat::Secs, true);
    Ok(Report {
        format: FORMAT.into(),
        id: format!("LW-{}-{}", &id[..6], &id[6..]),
        app_version: env!("CARGO_PKG_VERSION").into(),
        result: if out.clean() { "erased" } else { "incomplete" }.into(),
        method: method.describe().into(),
        standard: standard.into(),
        bytes_written: out.bytes_written,
        bytes_verified: out.bytes_verified,
        mismatched_bytes: out.mismatched_bytes,
        unwritable_bytes: out.unwritable_bytes,
        items: out.items,
        problems: match (target.kind.as_str(), out.problems.len()) {
            ("files", n) if n > 0 => vec![format!("{n} items could not be erased")],
            _ => out.problems.clone(),
        },
        limits: vec![limit.into()],
        started_at: stamp(started),
        finished_at: stamp(finished),
        duration_secs: (finished - started).num_seconds().max(0) as u64,
        computer: hostname::get().map(|h| h.to_string_lossy().into()).unwrap_or_default(),
        os: sysinfo::System::long_os_version().unwrap_or_else(|| std::env::consts::OS.into()),
        target,
    })
}

/// This installation's key, made the first time it is needed.
pub fn load_key(file: &Path) -> Result<SigningKey> {
    if file.exists() {
        let raw: [u8; 32] = std::fs::read(file)?.try_into().ok()
            .with_context(|| format!("The signing key at {} is damaged", file.display()))?;
        return Ok(SigningKey::from_bytes(&raw));
    }
    let raw = crate::raw::seed()?;
    if let Some(d) = file.parent() {
        std::fs::create_dir_all(d)?;
    }
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    std::io::Write::write_all(&mut o.open(file)?, &raw)?;
    Ok(SigningKey::from_bytes(&raw))
}

pub fn sign(report: Report, key: &SigningKey) -> Result<Signed> {
    let msg = canonical(&serde_json::to_value(&report)?);
    Ok(Signed {
        report,
        public_key: B64.encode(key.verifying_key().to_bytes()),
        signature: B64.encode(key.sign(msg.as_bytes()).to_bytes()),
    })
}

/// A short form of a public key that people can compare by eye.
pub fn fingerprint(public_key: &str) -> Result<String> {
    let h = Sha256::digest(B64.decode(public_key)?);
    Ok(h[..8].chunks(2).map(|c| format!("{:02X}{:02X}", c[0], c[1])).collect::<Vec<_>>().join(" "))
}

pub fn fingerprint_of(key: &SigningKey) -> Result<String> {
    fingerprint(&B64.encode(key.verifying_key().to_bytes()))
}

/// Checks the text as given, so a field this version does not know still counts.
pub fn verify(json: &str) -> Result<Signed> {
    let v: Value = serde_json::from_str(json).ok().context("This is not a Lastwrite report.")?;
    if v["report"]["format"] != FORMAT {
        bail!("This is not a Lastwrite report.");
    }
    let signed: Signed = serde_json::from_value(v.clone()).ok().context("Part of this report is missing.")?;
    let key: [u8; 32] = B64.decode(&signed.public_key)?.try_into().ok().context("The key is malformed.")?;
    let sig = Signature::from_slice(&B64.decode(&signed.signature)?).ok().context("The signature is malformed.")?;
    VerifyingKey::from_bytes(&key)?
        .verify_strict(canonical(&v["report"]).as_bytes(), &sig)
        .ok()
        .context("The signature does not match. This report was changed after it was signed.")?;
    Ok(signed)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample(out: Outcome) -> Signed {
        let job = Job::Files { paths: vec!["/secret-name".into()], method: Method::Random };
        let t = tempfile::tempdir().unwrap();
        let file = t.path().join("k/key");
        let key = load_key(&file).unwrap();
        assert_eq!(load_key(&file).unwrap().to_bytes(), key.to_bytes());
        sign(build(&job, &out, Utc::now(), Utc::now()).unwrap(), &key).unwrap()
    }
    #[test]
    fn survives_reformatting_but_not_editing() {
        let s = sample(Outcome { items: 3, ..Default::default() });
        let pretty = serde_json::to_string_pretty(&s).unwrap();
        assert!(!pretty.contains("secret-name"));
        verify(&pretty).unwrap();
        assert!(verify(&pretty.replace("\"items\": 3", "\"items\": 4")).is_err());
    }
    #[test]
    fn adding_a_field_breaks_the_signature() {
        let mut v = serde_json::to_value(sample(Outcome::default())).unwrap();
        v["report"]["approved_by"] = "someone".into();
        assert!(verify(&v.to_string()).is_err());
    }
    #[test]
    fn trouble_is_never_reported_as_erased() {
        for o in [
            Outcome { mismatched_bytes: 1, ..Default::default() },
            Outcome { cancelled: true, ..Default::default() },
            Outcome { problems: vec!["x".into()], ..Default::default() },
        ] {
            assert_eq!(sample(o).report.result, "incomplete");
        }
    }
    #[test]
    fn the_pdf_is_well_formed() {
        let pdf = crate::pdf::render(&sample(Outcome::default())).unwrap();
        let text = String::from_utf8(pdf).unwrap();
        let at: usize = text.lines().rev().nth(1).unwrap().parse().unwrap();
        assert!(text[at..].starts_with("xref"));
    }
}
