use laravel::model::{BelongsTo, model};
use laravel::time::Timestamp;

/// A blog post.
#[model]
#[serde(rename_all = "camelCase")]
pub struct Post {
    pub id: u64,
    /// The post's title.
    pub title: String,
    pub published_at: Option<Timestamp>,
    pub status: Status,
    #[serde(skip)]
    pub secret: String,

    #[belongs_to]
    pub author: BelongsTo<User>,
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Draft,
    InReview,
    Published,
}
