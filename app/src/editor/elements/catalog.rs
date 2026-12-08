use pixlr_engine::ElementInfo;
use serde::Deserialize;
use std::collections::HashSet;

pub const COLLECTIONS: [(&str, &str); 3] = [
    ("fluent-emoji-flat", "Fluent Emoji"),
    ("noto", "Noto Emoji"),
    ("openmoji", "OpenMoji"),
];
pub const API: &str = "https://api.iconify.design";
pub const LIMIT: usize = 48;

// Asset-specific references matter for flags with jurisdiction-specific terms.
// Unknown flag aliases are omitted until their source can be identified.
fn region_flag(icon: &str) -> Option<&'static str> {
    let region = icon
        .strip_prefix("flag-for-")
        .or_else(|| icon.strip_prefix("flag-"))?;
    Some(match region {
        "armenia" => "Armenia",
        "azerbaijan" => "Azerbaijan",
        "jersey" => "Jersey",
        "kyrgyzstan" => "Kyrgyzstan",
        "kazakhstan" => "Kazakhstan",
        "moldova" => "Moldova",
        "mexico" => "Mexico",
        "malaysia" => "Malaysia",
        "serbia" => "Serbia",
        "mayotte" => "Mayotte_(local)",
        "canada" => "Canada",
        "brazil" => "Brazil",
        "france" => "France",
        "germany" => "Germany",
        "japan" => "Japan",
        "united-states" => "the_United_States",
        "united-kingdom" => "the_United_Kingdom",
        _ => return None,
    })
}

pub fn parts(id: &str) -> Option<(&str, &str)> {
    let (set, icon) = id.split_once(':')?;
    if !COLLECTIONS.iter().any(|item| item.0 == set)
        || icon.is_empty()
        || icon.len() > 150
        || !icon.split('-').all(|p| {
            !p.is_empty()
                && p.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        })
    {
        return None;
    }
    // Region flags have per-asset source notices upstream. Only offer artwork
    // for which Layr can embed the applicable collection notice.
    if set == "noto"
        && icon.split('-').any(|word| matches!(word, "flag" | "flags"))
        && region_flag(icon).is_none()
    {
        return None;
    }
    Some((set, icon))
}

pub fn image_url(id: &str) -> Option<String> {
    let (set, icon) = parts(id)?;
    Some(format!("{API}/{set}/{icon}.svg"))
}

pub fn search_url(query: &str, collection: &str, start: usize) -> String {
    let sets = if COLLECTIONS.iter().any(|s| s.0 == collection) {
        collection
    } else {
        "fluent-emoji-flat,noto,openmoji"
    };
    let mut encoded = String::new();
    for byte in query.trim().bytes() {
        use std::fmt::Write;
        if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
            encoded.push(byte.into())
        } else {
            let _ = write!(encoded, "%{byte:02X}");
        }
    }
    format!("{API}/search?query={encoded}&prefixes={sets}&limit={LIMIT}&start={start}")
}

pub fn status_error(status: u16) -> Option<&'static str> {
    match status {
        200..=299 => None,
        429 => Some("Iconify is receiving too many requests. Wait a moment and retry."),
        404 => Some("This element is no longer available."),
        _ => Some("Iconify could not complete the request. Try again."),
    }
}

#[derive(Deserialize)]
struct Response {
    icons: Vec<String>,
}

pub fn search_results(body: &str, collection: &str) -> Result<(Vec<String>, bool), String> {
    let response: Response =
        serde_json::from_str(body).map_err(|_| "Iconify returned an unreadable response.")?;
    let more = response.icons.len() >= LIMIT;
    let mut seen = HashSet::new();
    let ids = response
        .icons
        .into_iter()
        .take(LIMIT)
        .filter(|id| {
            parts(id).is_some_and(|(set, _)| collection.is_empty() || collection == set)
                && seen.insert(id.clone())
        })
        .collect();
    Ok((ids, more))
}

pub fn attribution(id: &str) -> Option<ElementInfo> {
    let (set, icon) = parts(id)?;
    let region_notice;
    let (author, license, url, notice) = match set {
        "noto" if region_flag(icon).is_some() => {
            let flag = region_flag(icon)?;
            region_notice = format!("Noto region-flags credits the original flag artwork to Wikimedia contributors and identifies it as public-domain or otherwise exempt. See the individual file for the jurisdiction, contributors and terms: https://commons.wikimedia.org/wiki/File:Flag_of_{flag}.svg");
            ("Wikimedia Commons and Noto Emoji contributors", "Region flag source terms", "https://github.com/googlefonts/noto-emoji/blob/main/third_party/region-flags/LICENSE", region_notice.as_str())
        }
        "fluent-emoji-flat" => ("Microsoft Corporation", "MIT", "https://github.com/microsoft/fluentui-emoji/blob/main/LICENSE", include_str!("fluent-license.txt")),
        "noto" => ("Google Noto Emoji contributors", "Apache-2.0", "https://github.com/googlefonts/noto-emoji/blob/main/LICENSE", "Copyright Google LLC and the Noto Emoji contributors. Noto Emoji artwork licensed under the Apache License, Version 2.0."),
        "openmoji" => ("OpenMoji contributors", "CC BY-SA 4.0", "https://creativecommons.org/licenses/by-sa/4.0/", "All emojis designed by OpenMoji – the open-source emoji and icon project. Share adaptations under the same license."),
        _ => return None,
    };
    Some(ElementInfo {
        source: id.to_string(),
        author: author.into(),
        license: license.into(),
        license_url: url.into(),
        source_url: format!("https://icon-sets.iconify.design/{set}/{icon}/"),
        mime: "image/svg+xml".into(),
        notice: format!(
            "{notice}\nLayr normalized the SVG for embedding and rendered it for placement."
        ),
        width: 0,
        height: 0,
    })
}

pub fn credit_text(items: &[ElementInfo]) -> String {
    let mut out = String::from("Layr project artwork credits\n");
    let mut seen = HashSet::new();
    for info in items.iter().filter(|info| seen.insert(&info.source)) {
        out.push_str(&format!(
            "\n{}\n{}\n{} {}\n{}\n{}\n",
            info.source, info.author, info.license, info.license_url, info.source_url, info.notice
        ));
    }
    if items.iter().any(|i| i.license == "Apache-2.0") {
        out.push_str(include_str!("apache-license.txt"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mocked_search_filters_duplicates_other_sets_and_unlicensed_flags() {
        let response = r#"{"icons":["noto:cat","noto:flag-for-unidentified-region","noto:cat","mdi:truck","openmoji:cat","openmoji:../../x","fluent-emoji-flat:cat-face"],"limit":48}"#;
        let (ids, more) = search_results(response, "").unwrap();
        assert_eq!(
            ids,
            ["noto:cat", "openmoji:cat", "fluent-emoji-flat:cat-face"]
        );
        assert!(!more);
        assert_eq!(
            search_results(response, "openmoji").unwrap().0,
            ["openmoji:cat"]
        );
        assert!(search_results("{}", "").is_err());
        assert!(status_error(429).unwrap().contains("retry"));
        assert!(search_results(r#"{"icons":[]}"#, "").unwrap().0.is_empty());
    }
    #[test]
    fn api_queries_and_embedded_notices_match_the_selected_collection() {
        assert!(search_url("cat & dog", "noto", 48)
            .ends_with("query=cat%20%26%20dog&prefixes=noto&limit=48&start=48"));
        let id = "fluent-emoji-flat:cat";
        let fluent = attribution(id).unwrap();
        let credits = credit_text(&[fluent.clone(), fluent]);
        assert!(credits.contains("Copyright (c) Microsoft Corporation."));
        assert_eq!(credits.matches("Layr normalized").count(), 1);
        assert!(attribution("openmoji:cat")
            .unwrap()
            .notice
            .contains("same license"));
        let flag = attribution("noto:flag-for-mexico").unwrap();
        assert!(flag.notice.contains("File:Flag_of_Mexico.svg"));
        assert_ne!(flag.license, "Apache-2.0");
    }
}
