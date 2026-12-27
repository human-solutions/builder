use crate::encoding::Encoding;
use icu_locale_core::LanguageIdentifier;

/// Negotiates the best encoding from the Accept-Encoding header.
///
/// Falls back to the uncompressed variant, which all clients can read, or to the
/// most preferred one when there is no uncompressed variant.
pub fn negotiate_encoding(accept_encoding: &str, available_encodings: &[Encoding]) -> Encoding {
    // Parse the Accept-Encoding header
    let mut preferences = Vec::new();

    for part in accept_encoding.split(',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }

        let (encoding_name, quality) = if let Some((name, q_part)) = part.split_once(';') {
            let quality = parse_quality(q_part.trim()).unwrap_or(1.0);
            (name.trim(), quality)
        } else {
            (part, 1.0)
        };

        // Skip zero-quality encodings
        if quality <= 0.0 {
            continue;
        }

        preferences.push((encoding_name, quality));
    }

    // Sort by quality (highest first)
    preferences.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));

    // Find the first matching encoding
    for (encoding_name, _) in preferences {
        if encoding_name == "*" {
            // Wildcard - return most preferred available
            return available_encodings
                .iter()
                .min_by_key(|encoding| encoding.preference_order())
                .copied()
                .unwrap_or(Encoding::Identity);
        }
        for &available in available_encodings {
            if matches_encoding(encoding_name, available) {
                return available;
            }
        }
    }

    if available_encodings.contains(&Encoding::Identity) {
        return Encoding::Identity;
    }
    available_encodings
        .iter()
        .min_by_key(|encoding| encoding.preference_order())
        .copied()
        .unwrap_or(Encoding::Identity)
}

/// Negotiates the best language from the Accept-Language header
/// or returns None when there is no match.
///
/// This is the first requested language that is available, or else the closest
/// available one with the same language: `en-US` matches `en`, `en` matches
/// `en-US` and `en-US` matches `en-GB`. Different scripts never match. The language
/// neutral `und` is the last choice.
pub fn negotiate_language(
    accept_language: &str,
    available_languages: &[LanguageIdentifier],
) -> Option<LanguageIdentifier> {
    accept_language
        .replace('_', "-")
        .split(',')
        .filter_map(|part| part.split(';').next()?.trim().parse().ok())
        .find_map(|req: LanguageIdentifier| {
            available_languages
                .iter()
                .filter(|lang| {
                    lang.language == req.language
                        && (lang.script == req.script
                            || lang.script.is_none()
                            || req.script.is_none())
                })
                // false is less than true, so the conditions are what to avoid
                .min_by_key(|lang| {
                    (
                        **lang != req,
                        lang.region != req.region,
                        lang.region.is_some(),
                        lang.script != req.script,
                        lang.variants != req.variants,
                        !is_main_region(lang),
                    )
                })
        })
        .or_else(|| {
            available_languages
                .iter()
                .find(|lang| lang.language.is_unknown())
        })
        .cloned()
}

/// `en-US`, `pt-BR`, `de-DE`, `fr-FR` and so on: preferred to for example `de-AT`
fn is_main_region(lang: &LanguageIdentifier) -> bool {
    lang.region.is_some_and(|region| {
        let region = region.as_str();
        match lang.language.as_str() {
            "en" => region == "US",
            "pt" => region == "BR",
            language => region.eq_ignore_ascii_case(language),
        }
    })
}

/// Parses a quality value from a q-parameter (e.g., "q=0.8")
fn parse_quality(q_part: &str) -> Option<f32> {
    if let Some(q_value) = q_part.strip_prefix("q=") {
        q_value.parse().ok()
    } else {
        None
    }
}

/// Checks if an encoding name from the Accept-Encoding header matches an available encoding
fn matches_encoding(encoding_name: &str, available: Encoding) -> bool {
    match encoding_name.to_lowercase().as_str() {
        "br" => available == Encoding::Brotli,
        "brotli" => available == Encoding::Brotli,
        "gzip" => available == Encoding::Gzip,
        "identity" => available == Encoding::Identity,
        "*" => true, // Wildcard matches any encoding
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use icu_locale_core::langid;

    #[test]
    fn test_negotiate_encoding_basic() {
        let available = [Encoding::Identity, Encoding::Gzip, Encoding::Brotli];

        assert_eq!(negotiate_encoding("br", &available), Encoding::Brotli);

        assert_eq!(negotiate_encoding("gzip", &available), Encoding::Gzip);

        assert_eq!(
            negotiate_encoding("identity", &available),
            Encoding::Identity
        );
    }

    #[test]
    fn test_negotiate_encoding_with_quality() {
        let available = [Encoding::Identity, Encoding::Gzip, Encoding::Brotli];

        // Higher quality should win
        assert_eq!(
            negotiate_encoding("gzip; q=0.8, br; q=0.9", &available),
            Encoding::Brotli
        );

        // Default quality is 1.0
        assert_eq!(
            negotiate_encoding("gzip, br; q=0.5", &available),
            Encoding::Gzip
        );
    }

    #[test]
    fn test_negotiate_encoding_fallback() {
        let available = [Encoding::Brotli, Encoding::Gzip, Encoding::Identity];

        for unsupported in ["", "zstd", "deflate", "br;q=0"] {
            assert_eq!(
                negotiate_encoding(unsupported, &available),
                Encoding::Identity
            );
        }

        // there is no uncompressed variant
        let available = [Encoding::Gzip, Encoding::Brotli];
        assert_eq!(negotiate_encoding("zstd", &available), Encoding::Brotli);
    }

    #[test]
    fn test_negotiate_encoding_wildcard() {
        let available = [Encoding::Identity, Encoding::Brotli];

        assert_eq!(
            negotiate_encoding("*", &available),
            Encoding::Brotli // Most preferred
        );
    }

    #[test]
    fn test_negotiate_language_basic() {
        let available = [langid!("en"), langid!("fr"), langid!("de")];

        assert_eq!(negotiate_language("fr", &available), Some(langid!("fr")));

        assert_eq!(
            negotiate_language("es", &available),
            None // No matching language, no fallback in this case
        );
    }

    #[test]
    fn test_negotiate_language_with_region() {
        let available = [langid!("en"), langid!("fr")];

        // en-US should match en
        assert_eq!(negotiate_language("en-US", &available), Some(langid!("en")));
    }

    #[test]
    fn test_negotiate_language_multiple() {
        let available = [langid!("en"), langid!("fr"), langid!("de")];

        // Should prefer first match in requested order
        assert_eq!(
            negotiate_language("es, fr, en", &available),
            Some(langid!("fr"))
        );
    }

    #[test]
    fn test_negotiate_language_closest() {
        for (requested, available, expected) in [
            // an exact match is better than a general one
            ("en-GB", "en en-GB", "en-GB"),
            ("en-GB", "en-US en", "en"),
            // without a general one, any region is better than nothing
            ("en-GB", "de en-US", "en-US"),
            // the main region is preferred
            ("de", "de-AT de-DE", "de-DE"),
            ("en", "en-GB en-US", "en-US"),
            ("pt", "pt-PT pt-BR", "pt-BR"),
            ("de", "de-AT de-CH", "de-AT"),
            // the order of the requested languages comes first
            ("en-GB, fr", "fr en-US", "en-US"),
            ("sv;q=0.9, fr;q=0.8", "en fr", "fr"),
            // scripts
            ("zh-Hant-TW", "zh-Hans zh-Hant", "zh-Hant"),
            ("zh-Hant", "zh-Hans", "-"),
            ("zh-TW", "zh-Hans zh", "zh"),
            ("sr", "sr-Latn", "sr-Latn"),
            // the separator can be an underscore
            ("fr_CA", "en fr", "fr"),
            // language neutral
            ("ja", "en und", "und"),
            ("ja, en", "und en", "en"),
            // ignored values
            ("*, not a language, fr", "en fr", "fr"),
            ("*", "en fr", "-"),
        ] {
            let available: Vec<_> = available.split(' ').map(|l| l.parse().unwrap()).collect();
            let found = negotiate_language(requested, &available)
                .map_or("-".to_string(), |lang| lang.to_string());
            assert_eq!(found, expected, "{requested} in {available:?}");
        }
    }

    #[test]
    fn test_negotiate_language_empty_available() {
        let available: [LanguageIdentifier; 0] = [];

        assert_eq!(negotiate_language("en", &available), None);
    }

    #[test]
    fn test_parse_quality() {
        assert_eq!(parse_quality("q=0.8"), Some(0.8));
        assert_eq!(parse_quality("q=1.0"), Some(1.0));
        assert_eq!(parse_quality("q=0"), Some(0.0));
        assert_eq!(parse_quality("charset=utf-8"), None);
        assert_eq!(parse_quality("q=invalid"), None);
    }
}
