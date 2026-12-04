use serde_json::Value;

use super::{
    ACADEMIC_BACKGROUND, CURRENT_ADDRESS, EVALUATION, JAPANESE_QUALIFICATION, LANGUAGE_SKILL, NATIONALITY_FOREIGNER,
    NATIONALITY_JAPANESE, Parsed, RESIDENCE_STATUS, SPECIFIED_SKILLED_WORKER_FIELD,
};

/// The agent's keys answered under another name: normal apply's.
const RENAMED: &[&str] = &[
    "last_name_kana",
    "first_name_kana",
    "birth_date",
    "years_of_job_type_experience",
    "desired_annual_income",
    "current_year_salary",
    "academic_background",
    "residence_status_type",
    "japanese_language_qualification",
];

/// Puts the normalised answer in normal apply's terms. Every field the agent answers is kept, but those normal apply
/// asks for are answered under its keys and in its values, so the board can fill its form in with them. A mapped
/// value outside the form's choices is null, never guessed.
pub fn from_parsed(parsed: Parsed) -> Parsed {
    let fields = normal_application_fields(&parsed);

    let mut prefill: Parsed = parsed
        .into_iter()
        .filter(|(key, _)| !RENAMED.contains(&key.as_str()))
        .collect();

    prefill.extend(fields);

    prefill
}

fn normal_application_fields(parsed: &Parsed) -> Parsed {
    let is_foreigner = parsed.get("nationality").and_then(Value::as_str) == Some(NATIONALITY_FOREIGNER);
    let foreign = |value: Value| if is_foreigner { value } else { Value::Null };

    let fields = [
        ("last_name", text(parsed, "last_name")),
        ("first_name", text(parsed, "first_name")),
        ("furigana_last_name", katakana(parsed, "last_name_kana")),
        ("furigana_first_name", katakana(parsed, "first_name_kana")),
        ("email", text(parsed, "email")),
        ("phone", text(parsed, "phone")),
        ("gender", gender(parsed)),
        ("dob", date(parsed, "birth_date")),
        (
            "nationality",
            one_of(parsed, "nationality", &[NATIONALITY_JAPANESE, NATIONALITY_FOREIGNER]),
        ),
        // 経験社数 and 直近の職種での経験年数, as jobins-api maps them; the form takes up to two digits...
        ("no_of_company_change", count(parsed, "no_of_company_change")),
        ("experience", count(parsed, "years_of_job_type_experience")),
        // Both in 万円, as the agent answers and the form asks...
        (
            "expected_salary",
            or_else(number(parsed, "desired_annual_income"), || {
                number(parsed, "desired_salary_min")
            }),
        ),
        ("recent_annual_salary", number(parsed, "current_year_salary")),
        ("education", one_of(parsed, "academic_background", ACADEMIC_BACKGROUND)),
        (
            "current_address_type",
            foreign(one_of(parsed, "current_address_type", CURRENT_ADDRESS)),
        ),
        ("country", foreign(country(parsed))),
        (
            "residence_status",
            foreign(one_of(parsed, "residence_status_type", RESIDENCE_STATUS)),
        ),
        (
            "residence_status_expiry_date",
            foreign(date(parsed, "residence_status_expiry_date")),
        ),
        (
            "japanese_language_level",
            foreign(one_of(
                parsed,
                "japanese_language_qualification",
                JAPANESE_QUALIFICATION,
            )),
        ),
        (
            "japanese_skills",
            foreign(one_of(parsed, "japanese_skills", LANGUAGE_SKILL)),
        ),
        (
            "specified_skilled_worker_field",
            foreign(one_of(
                parsed,
                "specified_skilled_worker_field",
                SPECIFIED_SKILLED_WORKER_FIELD,
            )),
        ),
        (
            "specified_skills_evaluation_exam",
            foreign(one_of(parsed, "specified_skills_evaluation_exam", EVALUATION)),
        ),
        (
            "nursing_japanese_evaluation_exam",
            foreign(one_of(parsed, "nursing_japanese_evaluation_exam", EVALUATION)),
        ),
    ];

    fields
        .into_iter()
        .map(|(key, value)| (key.to_string(), value))
        .collect()
}

fn text(parsed: &Parsed, key: &str) -> Value {
    match parsed.get(key).and_then(Value::as_str).map(str::trim) {
        Some(value) if !value.is_empty() => value.into(),
        _ => Value::Null,
    }
}

/// Furigana as the form takes it (the board's KATAKANA rule): romaji, or kana with a space, is null.
fn katakana(parsed: &Parsed, key: &str) -> Value {
    keep_if(text(parsed, key), |value| {
        let mut chars = value.chars();

        chars.next().is_some_and(|first| matches!(first, 'ァ'..='ヴ'))
            && chars.all(|char| matches!(char, 'ァ'..='ヴ' | 'ー' | '・'))
    })
}

fn date(parsed: &Parsed, key: &str) -> Value {
    keep_if(text(parsed, key), |value| {
        let bytes = value.as_bytes();

        bytes.len() == 10
            && bytes.iter().enumerate().all(|(index, byte)| match index {
                4 | 7 => *byte == b'-',
                _ => byte.is_ascii_digit(),
            })
    })
}

fn gender(parsed: &Parsed) -> Value {
    match parsed.get("gender").and_then(Value::as_str) {
        Some("male") => "Male".into(),
        Some("female") => "Female".into(),
        _ => Value::Null,
    }
}

fn count(parsed: &Parsed, key: &str) -> Value {
    match parsed.get(key).and_then(Value::as_i64) {
        Some(value @ 0..=99) => value.into(),
        _ => Value::Null,
    }
}

fn number(parsed: &Parsed, key: &str) -> Value {
    match parsed.get(key) {
        Some(Value::Number(value)) if value.as_f64().is_some_and(|value| value >= 0.0) => Value::Number(value.clone()),
        _ => Value::Null,
    }
}

fn one_of(parsed: &Parsed, key: &str, choices: &[&str]) -> Value {
    match parsed.get(key).and_then(Value::as_str) {
        Some(value) if choices.contains(&value) => value.into(),
        _ => Value::Null,
    }
}

fn country(parsed: &Parsed) -> Value {
    keep_if(text(parsed, "country"), |value| {
        value.len() == 2 && value.bytes().all(|byte| byte.is_ascii_alphabetic())
    })
    .as_str()
    .map_or(Value::Null, |code| code.to_ascii_uppercase().into())
}

fn keep_if(value: Value, keep: impl Fn(&str) -> bool) -> Value {
    match value.as_str() {
        Some(text) if keep(text) => value,
        _ => Value::Null,
    }
}

fn or_else(value: Value, fallback: impl FnOnce() -> Value) -> Value {
    if value.is_null() { fallback() } else { value }
}
