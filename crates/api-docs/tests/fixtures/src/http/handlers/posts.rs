use laravel::prelude::*;

use crate::models::Post;

#[laravel::input]
pub struct StorePost {
    #[validate(required, max_length(255))]
    title: String,
    #[validate(email)]
    contact: Option<String>,
    #[validate(one_of("draft", "published"))]
    status: String,
}

#[laravel::input]
pub struct ListPosts {
    /// The page to show.
    #[validate(min_value(1))]
    page: Option<u32>,
}

/// The post was not found.
#[derive(Debug, thiserror::Error, Status)]
#[error("No such post.")]
#[status(404)]
pub struct PostMissing;

/// Lists the posts, newest first.
pub async fn index(Query(query): Query<ListPosts>) -> Json<Vec<Post>> {
    todo!()
}

/// Creates a post.
pub async fn store(Valid(input): Valid<StorePost>) -> laravel::Result<(StatusCode, Json<Post>)> {
    let post = create!(Post { title: input.title }).await?;

    Ok((StatusCode::CREATED, Json(post)))
}

/// Shows a post.
pub async fn show(Path(id): Path<u64>) -> Result<Json<Post>, PostMissing> {
    todo!()
}

/// Deletes a post.
pub async fn destroy(Path(id): Path<u64>) -> Result<StatusCode, PostMissing> {
    Ok(StatusCode::NO_CONTENT)
}
