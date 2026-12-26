//! A one-page PDF of a report, written by hand with the built-in Helvetica.

use crate::cert::{fingerprint, Signed};
use anyhow::Result;
use std::fmt::Write;

fn group(n: u64) -> String {
    let s = n.to_string();
    let mut o = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            o.push(',');
        }
        o.push(c);
    }
    o
}

/// WinAnsi text; what the built-in fonts cannot show becomes "?".
fn esc(s: &str) -> String {
    let mut o = String::new();
    for c in s.chars() {
        match c {
            '(' | ')' | '\\' => {
                o.push('\\');
                o.push(c)
            }
            ' '..='~' => o.push(c),
            '\u{a0}'..='\u{ff}' => {
                let _ = write!(o, "\\{:03o}", c as u32);
            }
            _ => o.push('?'),
        }
    }
    o
}

fn wrap(s: &str, width: usize) -> Vec<String> {
    let mut lines = vec![];
    let mut line = String::new();
    for word in s.split_whitespace() {
        let mut word: Vec<char> = word.chars().collect();
        if !line.is_empty() && line.chars().count() + 1 + word.len() > width {
            lines.push(std::mem::take(&mut line));
        }
        while word.len() > width {
            lines.push(word.drain(..width).collect());
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.extend(word);
    }
    lines.push(line);
    lines
}

pub fn render(s: &Signed) -> Result<Vec<u8>> {
    let r = &s.report;
    let ok = r.result == "erased";
    let mut rows: Vec<(&str, String)> = vec![];
    let mut add = |k, v: &str| {
        if !v.is_empty() {
            rows.push((k, v.to_string()))
        }
    };
    add("Result", if ok { "Everything was overwritten without errors" } else { "Not finished, or finished with errors. Do not treat as erased" });
    add("Target", &r.target.name);
    add("Serial number", &r.target.serial);
    add("Location", &r.target.location);
    add("Size", &format!("{} bytes", group(r.target.size_bytes)));
    add("Connection", &r.target.bus.to_uppercase());
    add("Method", &r.method);
    add("Basis", &r.standard);
    add("Written", &format!("{} bytes", group(r.bytes_written)));
    if r.target.kind != "space" {
        add("Read back", &format!("{} bytes, {} wrong", group(r.bytes_verified), group(r.mismatched_bytes)));
        add("Refused by drive", &format!("{} bytes", group(r.unwritable_bytes)));
    }
    add("Took", &format!("{} h {} min {} s", r.duration_secs / 3600, r.duration_secs / 60 % 60, r.duration_secs % 60));
    add("Computer", &format!("{}, {}", r.computer, r.os));
    r.problems.iter().take(4).for_each(|p| add("Problem", p));
    r.limits.iter().for_each(|p| add("Limit", p));
    add("Signing key", &fingerprint(&s.public_key)?);
    add("Signature", &s.signature);

    let mut body = String::new();
    let put = |c: &mut String, x: f32, y: f32, size: f32, bold: bool, grey: f32, t: &str| {
        let _ = writeln!(c, "BT /F{} {size} Tf {grey} g {x} {y} Td ({}) Tj ET", 1 + bold as u8, esc(t));
    };
    put(&mut body, 56.0, 770.0, 11.0, true, 0.0, "Lastwrite");
    put(&mut body, 56.0, 716.0, 30.0, true, 0.0, if ok { "Erase report" } else { "Erase report: incomplete" });
    let when = r.finished_at.replace('T', " ").replace('Z', " UTC");
    put(&mut body, 56.0, 696.0, 11.0, false, 0.35, &format!("{}    {when}", r.id));
    let mut y = 656.0;
    for (k, v) in rows {
        let _ = writeln!(body, "0.82 G 0.5 w 56 {0} m 539 {0} l S", y + 15.0);
        put(&mut body, 56.0, y, 10.5, false, 0.35, k);
        for l in wrap(&v, 66) {
            put(&mut body, 176.0, y, 10.5, false, 0.0, &l);
            y -= 14.0;
        }
        y -= 9.0;
    }
    put(&mut body, 56.0, 48.0, 9.0, false, 0.35,
        "This page is a summary. The signed JSON file is the original: open it in Lastwrite to check it.");

    let objs = [
        "<</Type/Catalog/Pages 2 0 R>>".to_string(),
        "<</Type/Pages/Kids[3 0 R]/Count 1>>".into(),
        "<</Type/Page/Parent 2 0 R/MediaBox[0 0 595 842]/Contents 4 0 R/Resources<</Font<</F1 5 0 R/F2 6 0 R>>>>>>".into(),
        format!("<</Length {}>>stream\n{body}\nendstream", body.len() + 1),
        "<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>".into(),
        "<</Type/Font/Subtype/Type1/BaseFont/Helvetica-Bold/Encoding/WinAnsiEncoding>>".into(),
    ];
    let mut pdf = String::from("%PDF-1.4\n");
    let mut xref = String::from("xref\n0 7\n0000000000 65535 f \n");
    for (i, o) in objs.iter().enumerate() {
        let _ = writeln!(xref, "{:010} 00000 n ", pdf.len());
        let _ = writeln!(pdf, "{} 0 obj{o}endobj", i + 1);
    }
    let at = pdf.len();
    let _ = write!(pdf, "{xref}trailer<</Size 7/Root 1 0 R>>\nstartxref\n{at}\n%%EOF\n");
    Ok(pdf.into_bytes())
}
