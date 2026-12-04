use laravel::http::middleware::{LimitUploads, Throttle, Timeout};
use laravel::prelude::*;

use crate::config::services::ResumeAgent;
use crate::http::handlers::resume_parses;

pub fn routes(route: &mut Router, resume_agent: &ResumeAgent) {
    // AI resume parsing of uploaded documents, to prefill the normal-apply form: public, limited per IP...
    route
        .post("/candidate/resumes/parse", resume_parses::store)
        .middleware(Throttle::per_hour(resume_agent.rate_limit).bucket("resume-parses"))
        .middleware(LimitUploads::megabytes(55))
        .middleware(Timeout::after(resume_agent.request_limit()));

    route.fallback(async || laravel::abort(404));
}
