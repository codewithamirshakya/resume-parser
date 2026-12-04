use laravel::schedule::{self, Schedule};

use crate::models::ResumeParseResult;

#[schedule::tasks]
fn schedule(schedule: &mut Schedule) {
    schedule.call(prune_resume_parse_results).daily();
}

/// Kept answers hold candidates' details, so none outlives its expiry by more than a day...
async fn prune_resume_parse_results() -> laravel::Result<()> {
    ResumeParseResult::prune().await?;

    Ok(())
}
