//! Human-readable size parsing for `.wslconfig` values such as `8GB`, `512MB`
//! or a plain byte count.

/// Parses a size string (`8GB`, `512 MB`, `1024`, `2TB`, …) into bytes.
///
/// Units are binary multiples (1KB = 1024) which is how WSL interprets them.
pub fn parse_size(input: &str) -> Option<u64> {
    let s = input.trim();
    if s.is_empty() {
        return None;
    }

    // Split into numeric prefix and unit suffix.
    let split_at = s.find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '_')).unwrap_or(s.len());
    let (num_part, unit_part) = s.split_at(split_at);
    let num_clean: String = num_part.chars().filter(|c| *c != '_').collect();
    if num_clean.is_empty() {
        return None;
    }

    let multiplier: u64 = match unit_part.trim().to_ascii_uppercase().as_str() {
        "" | "B" => 1,
        "K" | "KB" | "KIB" => 1 << 10,
        "M" | "MB" | "MIB" => 1 << 20,
        "G" | "GB" | "GIB" => 1 << 30,
        "T" | "TB" | "TIB" => 1u64 << 40,
        _ => return None,
    };

    if let Ok(int) = num_clean.parse::<u64>() {
        return int.checked_mul(multiplier);
    }

    // Fractional value, e.g. "1.5GB".
    let value: f64 = num_clean.parse().ok()?;
    if !value.is_finite() || value < 0.0 {
        return None;
    }
    let bytes = value * multiplier as f64;
    if bytes > u64::MAX as f64 {
        return None;
    }
    Some(bytes.round() as u64)
}

/// Formats a byte count using the largest binary unit (`8GB`, `512MB`, …).
pub fn format_size(bytes: u64) -> String {
    const UNITS: [(&str, u64); 4] = [("TB", 1 << 40), ("GB", 1 << 30), ("MB", 1 << 20), ("KB", 1 << 10)];
    for (unit, factor) in UNITS {
        if bytes >= factor {
            if bytes % factor == 0 {
                return format!("{}{}", bytes / factor, unit);
            }
            return format!("{:.1}{}", bytes as f64 / factor as f64, unit);
        }
    }
    format!("{bytes}B")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_common_units() {
        assert_eq!(parse_size("8GB"), Some(8 << 30));
        assert_eq!(parse_size("8gb"), Some(8 << 30));
        assert_eq!(parse_size(" 512 MB "), Some(512 << 20));
        assert_eq!(parse_size("1024"), Some(1024));
        assert_eq!(parse_size("1TB"), Some(1 << 40));
        assert_eq!(parse_size("1.5GB"), Some((1.5 * 1073741824.0) as u64));
        assert_eq!(parse_size("2GiB"), Some(2 << 30));
    }

    #[test]
    fn rejects_garbage() {
        assert_eq!(parse_size(""), None);
        assert_eq!(parse_size("GB"), None);
        assert_eq!(parse_size("8XB"), None);
        assert_eq!(parse_size("-1GB"), None);
    }

    #[test]
    fn formats() {
        assert_eq!(format_size(8 << 30), "8GB");
        assert_eq!(format_size(512 << 20), "512MB");
        assert_eq!(format_size(100), "100B");
        assert_eq!(format_size(1536 << 20), "1.5GB");
    }
}
