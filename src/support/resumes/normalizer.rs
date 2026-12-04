use serde_json::Value;

use super::kana::to_full_width_katakana;
use super::{NATIONALITY_FOREIGNER, NATIONALITY_JAPANESE, Parsed, RESIDENCE_NONE, RESIDENCE_SPECIFIED_SKILLS};

const FOREIGNER_ONLY_FIELDS: &[&str] = &[
    "country",
    "current_address_type",
    "residence_status_type",
    "residence_status_expiry_date",
    "japanese_language_qualification",
    "specified_skilled_worker_field",
    "specified_skills_evaluation_exam",
    "nursing_japanese_evaluation_exam",
    "japanese_skills",
];

/// Fields whose presence implies foreign nationality, used only when the nationality is unstated.
const FOREIGNER_SIGNAL_FIELDS: &[&str] = &[
    "country",
    "residence_status_type",
    "residence_status_expiry_date",
    "japanese_language_qualification",
    "specified_skilled_worker_field",
    "specified_skills_evaluation_exam",
    "nursing_japanese_evaluation_exam",
];

const JAPANESE_NEEDLES: &[&str] = &["日本", "にほん", "ニホン", "japan", "japanese"];

/// Cleans the agent's answer as jobins-api's CandidateDataMapper does: a japanese candidate keeps no foreigner-only
/// field, a foreigner's residence-dependent fields are cleared when the residence status rules them out, and furigana
/// is full-width katakana. Contradictions are removed; nothing missing is filled in.
pub fn normalize(parsed: Parsed) -> Parsed {
    normalize_kana_fields(enforce_nationality_field_rules(parsed))
}

fn enforce_nationality_field_rules(mut parsed: Parsed) -> Parsed {
    let mut nationality = normalize_nationality(parsed.get("nationality"));

    let has_foreigner_signal = FOREIGNER_SIGNAL_FIELDS
        .iter()
        .any(|field| parsed.get(*field).is_some_and(is_filled));

    if nationality.is_none() && has_foreigner_signal {
        nationality = Some(NATIONALITY_FOREIGNER);
    }

    if let Some(nationality) = nationality {
        parsed.insert("nationality".into(), nationality.into());
    }

    if nationality != Some(NATIONALITY_FOREIGNER) {
        clear(&mut parsed, FOREIGNER_ONLY_FIELDS);

        return parsed;
    }

    let residence_status = parsed
        .get("residence_status_type")
        .and_then(Value::as_str)
        .map(str::to_owned);

    if !residence_status
        .as_deref()
        .is_some_and(|status| RESIDENCE_SPECIFIED_SKILLS.contains(&status))
    {
        clear(&mut parsed, &["specified_skilled_worker_field"]);
    }

    if residence_status.as_deref() == Some(RESIDENCE_NONE) {
        clear(&mut parsed, &["residence_status_expiry_date"]);
    }

    parsed
}

fn normalize_nationality(nationality: Option<&Value>) -> Option<&'static str> {
    let value = nationality?.as_str()?.trim().to_lowercase();

    if value.is_empty() {
        return None;
    }

    if value == NATIONALITY_JAPANESE {
        return Some(NATIONALITY_JAPANESE);
    }

    if value == NATIONALITY_FOREIGNER {
        return Some(NATIONALITY_FOREIGNER);
    }

    if JAPANESE_NEEDLES.iter().any(|needle| value.contains(needle)) {
        return Some(NATIONALITY_JAPANESE);
    }

    Some(NATIONALITY_FOREIGNER)
}

fn normalize_kana_fields(mut parsed: Parsed) -> Parsed {
    for field in ["full_name_kana", "last_name_kana", "first_name_kana"] {
        let Some(value) = parsed.get_mut(field) else {
            continue;
        };

        *value = match value {
            Value::Null => continue,
            Value::String(kana) if kana.is_empty() => continue,
            Value::String(kana) => to_full_width_katakana(kana).into(),
            _ => Value::Null,
        };
    }

    parsed
}

/// Clears the fields the answer holds, leaving out those it doesn't.
fn clear(parsed: &mut Parsed, fields: &[&str]) {
    for field in fields {
        if let Some(value) = parsed.get_mut(*field) {
            *value = Value::Null;
        }
    }
}

/// Laravel's `filled()`: not null, not blank text and not an empty list or object.
fn is_filled(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::String(text) => !text.trim().is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(fields) => !fields.is_empty(),
        Value::Bool(_) | Value::Number(_) => true,
    }
}
