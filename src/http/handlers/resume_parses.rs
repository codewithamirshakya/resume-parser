use laravel::http::UploadedFile;
use laravel::prelude::*;
use serde_json::{Value, json};

use crate::actions::{ResumeParserUnavailable, parse_resumes};

/// Up to 5 PDFs of at most 10 MB each, a 履歴書 and a 職務経歴書 for example.
#[laravel::input]
#[validate(anyone)]
pub struct ParseResumes {
    #[validate(required, min_items(1), max_items(5), mimes("pdf"), max_kilobytes(10240))]
    files: Vec<UploadedFile>,
}

/// Parses the resumes into the fields `POST /api/candidate/normal-applications` takes. A field the documents do not
/// state, or a mapped value outside the form's choices, is null. Answers 502 when the agent cannot be used, so the
/// form is filled in by hand.
pub async fn store(Valid(input): Valid<ParseResumes>) -> Result<Json<Value>, ResumeParserUnavailable> {
    let parsed = parse_resumes(&input.files).await?;

    Ok(Json(json!({ "data": parsed })))
}
