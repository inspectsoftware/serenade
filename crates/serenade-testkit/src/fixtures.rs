use std::{fs, io, path::PathBuf};

use serde_json::{Map, Value, json};

const LONGEST_TEXT: usize = 120;
const ROWS_KEPT: usize = 4;
const TOKENS: [&str; 2] = ["continuation", "token"];
const CHOICE: &str = "musicFormBooleanChoice";

const PERSONAL_OR_USELESS: [&str; 64] = [
    "accessibility",
    "accessibilityData",
    "accessibilityPauseData",
    "accessibilityPlayData",
    "activeBackgroundColor",
    "activeScaleFactor",
    "avatar",
    "background",
    "backgroundColor",
    "channelThumbnailSupportedRenderers",
    "clickTrackingParams",
    "commandMetadata",
    "confirmDialogRenderer",
    "contentPosition",
    "currentVideoEndpoint",
    "detailedMetadataSnippets",
    "displayPriority",
    "displayStyle",
    "expandableMetadata",
    "feedbackToken",
    "flexColumnDisplayStyle",
    "iconColor",
    "iconLoadingColor",
    "inlinePlaybackEndpoint",
    "itemHeight",
    "likeButton",
    "loadingIndicatorColor",
    "loggingContext",
    "loggingDirectives",
    "menu",
    "microformat",
    "modalEndpoint",
    "moreButton",
    "multiSelectCheckbox",
    "pauseIcon",
    "playIcon",
    "playbackTracking",
    "playerOverlays",
    "playerParams",
    "playingIcon",
    "playlistSetVideoId",
    "queueContextParams",
    "reportFormModalRenderer",
    "responseContext",
    "rippleTarget",
    "searchHeaderRenderer",
    "searchVideoResultEntityKey",
    "secondaryBackgroundColor",
    "serializedShareEntity",
    "shareEndpoint",
    "shuffleToggleButton",
    "subHeaderChipCloud",
    "subscribeButtonRenderer",
    "thumbnailCrop",
    "thumbnailOverlays",
    "thumbnailScale",
    "toggledAccessibilityData",
    "topbar",
    "trackingParam",
    "trackingParams",
    "videoPlaybackPositionFeedbackToken",
    "videoReporting",
    "visitorData",
    "watchEndpointSupportedOnesieConfig",
];

const ROWS: [&str; 8] = [
    "musicTwoRowItemRenderer",
    "musicResponsiveListItemRenderer",
    "musicMultiRowListItemRenderer",
    "musicNavigationButtonRenderer",
    "playlistPanelVideoRenderer",
    "playlistPanelVideoWrapperRenderer",
    "searchSuggestionRenderer",
    "videoRenderer",
];

fn folder() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures")
}

pub fn fixture(name: &str) -> Value {
    let path = folder().join(format!("{name}.json"));
    let text = fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    serde_json::from_slice(&text).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

pub fn fixture_names() -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(folder())
        .expect("the fixture folder is part of the repository")
        .filter_map(|entry| {
            let name = entry.ok()?.file_name().into_string().ok()?;
            Some(name.strip_suffix(".json")?.to_owned())
        })
        .collect();
    names.sort();
    names
}

pub fn save_fixture(name: &str, answer: &Value) -> io::Result<usize> {
    let mut text = serde_json::to_string_pretty(&cleaned(answer))?;
    text.push('\n');
    fs::write(folder().join(format!("{name}.json")), &text)?;
    Ok(text.len())
}

fn cleaned(value: &Value) -> Value {
    match value {
        Value::Object(fields) => Value::Object(
            fields
                .iter()
                .filter(|(name, _)| !PERSONAL_OR_USELESS.contains(&name.as_str()))
                .map(|(name, inner)| match inner {
                    Value::String(_) if TOKENS.contains(&name.as_str()) => {
                        (name.clone(), name.as_str().into())
                    }
                    Value::Array(changes) if name == "mutations" => {
                        (name.clone(), choices(changes))
                    }
                    _ => (name.clone(), cleaned(inner)),
                })
                .collect::<Map<_, _>>(),
        ),
        Value::Array(items) => {
            let kept = if items.iter().any(is_row) {
                ROWS_KEPT
            } else {
                items.len()
            };
            let last_page_marker = items.iter().skip(kept).filter(|item| !is_row(item));
            Value::Array(
                items
                    .iter()
                    .take(kept)
                    .chain(last_page_marker)
                    .map(cleaned)
                    .collect(),
            )
        }
        Value::String(text) => Value::String(cleaned_text(text)),
        other => other.clone(),
    }
}

fn choices(changes: &[Value]) -> Value {
    changes
        .iter()
        .filter_map(|change| change["payload"].get(CHOICE))
        .map(|choice| json!({"payload": {CHOICE: {"opaqueToken": choice["opaqueToken"]}}}))
        .collect()
}

fn is_row(value: &Value) -> bool {
    ROWS.iter().any(|row| value.get(row).is_some())
}

fn cleaned_text(text: &str) -> String {
    if text.starts_with("https://") {
        return text.split('?').next().unwrap_or_default().to_owned();
    }
    if text.contains(' ') && text.chars().count() > LONGEST_TEXT {
        return text.chars().take(LONGEST_TEXT).collect();
    }
    text.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn personal_values_are_removed() {
        let answer = json!({
            "responseContext": {"visitorData": "planted-secret"},
            "contents": [{"trackingParams": "planted-secret", "title": "Song"}],
            "nextContinuationData": {"continuation": "planted-secret"},
            "frameworkUpdates": {"entityBatchUpdate": {"mutations": [
                {"entityKey": "planted-secret", "payload": {"downloadStatusEntity": "planted-secret"}},
                {"payload": {"musicFormBooleanChoice": {"opaqueToken": "DE"}}},
            ]}},
            "url": "https://r1.googlevideo.com/videoplayback?ip=planted-secret",
        });
        let clean = cleaned(&answer);
        assert!(!clean.to_string().contains("planted-secret"));
        assert_eq!(clean["contents"][0]["title"], "Song");
    }

    #[test]
    fn long_lists_and_texts_are_cut_but_the_continuation_stays() {
        let row = json!({"musicResponsiveListItemRenderer": {}});
        let more = json!({"continuationItemRenderer": {}});
        let mut rows = vec![row; 100];
        rows.push(more.clone());
        let clean = cleaned(&json!({"rows": rows, "text": "word ".repeat(100)}));
        let rows = clean["rows"].as_array().unwrap();
        assert_eq!(rows.len(), ROWS_KEPT + 1);
        assert_eq!(rows[ROWS_KEPT], more);
        assert_eq!(clean["text"].as_str().unwrap().len(), LONGEST_TEXT);
    }

    #[test]
    fn recorded_answers_hold_nothing_personal() {
        for name in fixture_names() {
            let answer = fixture(&name);
            assert_eq!(cleaned(&answer), answer, "{name} was not cleaned");
        }
    }
}
