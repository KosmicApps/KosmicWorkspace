//! Present the browser as Google Chrome in User-Agent Client Hints.
//!
//! CEF reports only `"Chromium"` in `Sec-CH-UA` and `navigator.userAgentData`, where
//! Chrome also lists `"Google Chrome"`. Some Google apps choose their code path from
//! this: Meet (Dec 2026) sends Chromium-only browsers call setup that Chromium 158's
//! WebRTC rejects ("BUNDLE group contains a codec collision", payload type 111), so
//! calls stay black. Adding the Chrome brand gets the same path as Chrome.

/// Client-hint headers that carry the brand list.
pub(crate) const HEADERS: &[&str] = &["sec-ch-ua", "sec-ch-ua-full-version-list"];

/// Adds `"Google Chrome"` with Chromium's version to a structured-header brand list
/// such as `"Not.A/Brand";v="24", "Chromium";v="158"`. Returns `None` if there is
/// nothing to change (already present, or no Chromium entry to copy the version from).
pub(crate) fn with_chrome(header: &str) -> Option<String> {
    if header.contains("\"Google Chrome\"") {
        return None;
    }
    let version = header.split(',').find_map(|entry| {
        let entry = entry.trim();
        let rest = entry.strip_prefix("\"Chromium\"")?;
        let v = rest.trim_start().strip_prefix(";v=")?;
        Some(v.trim().trim_matches('"').to_string())
    })?;
    Some(format!("{header}, \"Google Chrome\";v=\"{version}\""))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adds_chrome_with_the_chromium_version() {
        assert_eq!(
            with_chrome(r#""Not.A/Brand";v="24", "Chromium";v="158""#).as_deref(),
            Some(r#""Not.A/Brand";v="24", "Chromium";v="158", "Google Chrome";v="158""#)
        );
        assert_eq!(
            with_chrome(r#""Not.A/Brand";v="24.0.0.0", "Chromium";v="158.0.8127.108""#).as_deref(),
            Some(r#""Not.A/Brand";v="24.0.0.0", "Chromium";v="158.0.8127.108", "Google Chrome";v="158.0.8127.108""#)
        );
    }

    #[test]
    fn leaves_other_lists_alone() {
        assert_eq!(with_chrome(r#""Google Chrome";v="158", "Chromium";v="158""#), None);
        assert_eq!(with_chrome(r#""Not.A/Brand";v="24""#), None);
        assert_eq!(with_chrome(""), None);
    }
}
