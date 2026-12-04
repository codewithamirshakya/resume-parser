//! The resume agent's answer, cleaned and put in normal apply's terms. The choice lists are jobins-api's candidate
//! constants, copied so the answer matches jobins-api's.

mod kana;
mod normalizer;
mod prefill;

pub use normalizer::normalize;
pub use prefill::from_parsed as prefill;

pub type Parsed = serde_json::Map<String, serde_json::Value>;

pub const NATIONALITY_JAPANESE: &str = "japanese";
pub const NATIONALITY_FOREIGNER: &str = "foreigner";

pub const ACADEMIC_BACKGROUND: &[&str] = &[
    "junior_high_school_graduate",
    "high_school",
    "junior_college_technical_school",
    "university",
    "graduate_school",
];

pub const CURRENT_ADDRESS: &[&str] = &["domestic", "overseas"];

pub const EVALUATION: &[&str] = &["pass", "not_taken_fail"];

pub const JAPANESE_QUALIFICATION: &[&str] = &[
    "n1",
    "n2",
    "n3",
    "n4",
    "n5",
    "jft_basic_a1",
    "jft_basic_a2",
    "other",
    "not_taking_exam",
    "no_pass_history",
];

pub const RESIDENCE_SPECIFIED_SKILLS: &[&str] = &["specified_skilled_worker", "specified_skilled_worker_two"];

pub const RESIDENCE_NONE: &str = "no_status_of_residence";

pub const RESIDENCE_STATUS: &[&str] = &[
    "technology_humanities_international_services",
    "specified_skilled_worker",
    "specified_skilled_worker_two",
    "specified_activity_46",
    "technical_intern_training",
    "caregiver",
    "intra_company_transferee",
    "business_management",
    "skilled_worker",
    "entertainer",
    "education",
    "research_medical",
    "artist",
    "religious_activities",
    "journalism",
    "law",
    "accounting",
    "professor",
    "development_employment",
    "no_status_of_residence",
    "permanent_resident",
    "study_abroad",
    "long_term_resident",
    "other_resident",
];

pub const SPECIFIED_SKILLED_WORKER_FIELD: &[&str] = &[
    "caregiving",
    "food_service",
    "hospitality",
    "food_manufacturing",
    "auto_maintenance",
    "aviation",
    "agriculture",
    "building_cleaning",
    "industrial_manufacturing",
    "construction",
    "shipbuilding_marine",
    "fishery",
    "automobile_transportation",
    "railway",
    "forestry",
    "lumber_industry",
];

pub const LANGUAGE_SKILL: &[&str] = &["native_level", "superior", "intermediate", "primary"];
