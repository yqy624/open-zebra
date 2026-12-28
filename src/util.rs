//! UTF-8 safe character slicing, Python `:g` number formatting, banker's rounding, and date helpers.

use chrono::NaiveDate;

/// Python 3 `round()` equivalent (banker's rounding: ties round to even).
#[inline]
pub fn py_round(v: f64) -> i64 {
    if !v.is_finite() {
        return 0;
    }
    v.round_ties_even() as i64
}

/// Format float matching Python's `{val:g}` for engineering quantities (e.g. `600.0` -> `"600"`, `1297.4` -> `"1297.4"`).
pub fn fmt_g(v: f64) -> String {
    if !v.is_finite() || v == 0.0 {
        return "0".to_string();
    }
    let rounded4 = (v * 10000.0).round() / 10000.0;
    let use_v = if (v - rounded4).abs() < 1e-7 {
        rounded4
    } else {
        v
    };
    if (use_v - use_v.round()).abs() < 1e-9 && use_v.abs() < 1e15 {
        return format!("{}", use_v.round() as i64);
    }
    let s = format!("{:.6}", use_v);
    let trimmed = s.trim_end_matches('0').trim_end_matches('.');
    trimmed.to_string()
}

/// Count Unicode scalar values (code points), matching Python's `len(str)`.
#[inline]
pub fn char_count(s: &str) -> usize {
    s.chars().count()
}

/// Safely take up to `max_chars` Unicode characters, matching Python's `s[:max_chars]`.
pub fn slice_chars(s: &str, max_chars: usize) -> String {
    s.chars().take(max_chars).collect()
}

/// Truncate to `max_chars` characters, replacing the last character with `…` if truncated (matching `s[:max-1] + "…"`).
pub fn truncate_ellipsis_minus1(s: &str, max_chars: usize) -> String {
    let cnt = char_count(s);
    if cnt <= max_chars {
        s.to_string()
    } else if max_chars <= 1 {
        "…".to_string()
    } else {
        let mut out: String = s.chars().take(max_chars - 1).collect();
        out.push('…');
        out
    }
}

/// Escape XML / SVG attribute & text special characters.
pub fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(ch),
        }
    }
    out
}

/// Parse `YYYY-MM-DD`, `YYYY/M/D`, or `YYYY.M.D` with fallback to `2027-03-01`.
pub fn parse_date(s: &str, fallback: Option<NaiveDate>) -> NaiveDate {
    let default_dt = fallback.unwrap_or_else(|| NaiveDate::from_ymd_opt(2027, 3, 1).unwrap());
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return default_dt;
    }
    let head: String = trimmed
        .chars()
        .take(10)
        .map(|c| match c {
            '/' | '.' => '-',
            _ => c,
        })
        .collect();
    let parts: Vec<&str> = head.split('-').collect();
    if parts.len() >= 3 {
        if let (Ok(y), Ok(m), Ok(d)) = (
            parts[0].trim().parse::<i32>(),
            parts[1].trim().parse::<u32>(),
            parts[2]
                .trim()
                .chars()
                .take_while(|c| c.is_ascii_digit())
                .collect::<String>()
                .parse::<u32>(),
        ) {
            if let Some(dt) = NaiveDate::from_ymd_opt(y, m, d) {
                return dt;
            }
        }
    }
    default_dt
}
