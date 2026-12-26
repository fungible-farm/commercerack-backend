use chrono::{DateTime, Utc};
use commercerack_core::Money;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;
use validator::Validate;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ProductStatus {
    #[default]
    Draft,
    Active,
    Archived,
}

impl ProductStatus {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Active => "active",
            Self::Archived => "archived",
        }
    }
    #[must_use]
    pub fn parse(s: &str) -> Self {
        match s {
            "active" => Self::Active,
            "archived" => Self::Archived,
            _ => Self::Draft,
        }
    }
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ProductOption {
    pub id: Uuid,
    pub name: String,
    pub position: i32,
    pub values: Vec<String>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Variant {
    pub id: Uuid,
    pub product_id: Uuid,
    pub title: String,
    pub sku: Option<String>,
    pub barcode: Option<String>,
    pub price: Money,
    pub compare_at_price: Option<Money>,
    pub weight_g: i32,
    pub position: i32,
    /// Option values in product option order, e.g. `["Red", "L"]`.
    pub options: Vec<String>,
    /// Sellable quantity; `null` = not tracked / backorderable.
    pub available: Option<i64>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Product {
    pub id: Uuid,
    pub handle: String,
    pub title: String,
    pub description: String,
    pub status: ProductStatus,
    pub vendor: String,
    pub product_type: String,
    pub tags: Vec<String>,
    /// Page title for search engines; empty = use `title`.
    pub seo_title: String,
    /// Meta description for search engines; empty = use `description`.
    pub seo_description: String,
    pub options: Vec<ProductOption>,
    pub variants: Vec<Variant>,
    /// Images, by position (`POST /admin/api/v1/products/{id}/media`).
    pub media: Vec<Media>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Validate, ToSchema)]
pub struct OptionInput {
    #[validate(length(min = 1, max = 64))]
    pub name: String,
    #[validate(length(min = 1, max = 100))]
    pub values: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Validate, ToSchema)]
pub struct VariantInput {
    #[validate(length(max = 255))]
    pub title: Option<String>,
    #[validate(length(min = 1, max = 128))]
    pub sku: Option<String>,
    pub barcode: Option<String>,
    #[validate(range(min = 0))]
    pub price_minor: i64,
    #[validate(range(min = 0))]
    pub compare_at_minor: Option<i64>,
    #[serde(default)]
    #[validate(range(min = 0))]
    pub weight_g: i32,
    /// One value per product option, in option order.
    #[serde(default)]
    pub options: Vec<String>,
    /// Initial stock at the default location.
    #[serde(default)]
    #[validate(range(min = 0))]
    pub inventory_quantity: i32,
    #[serde(default = "yes")]
    pub track_inventory: bool,
    #[serde(default)]
    pub allow_backorder: bool,
}

fn yes() -> bool {
    true
}

#[derive(Debug, Clone, Deserialize, Validate, ToSchema)]
pub struct ProductInput {
    /// URL handle; derived from title when omitted.
    #[validate(length(min = 1, max = 255))]
    pub handle: Option<String>,
    #[validate(length(min = 1, max = 255))]
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub status: ProductStatus,
    #[serde(default)]
    pub vendor: String,
    #[serde(default)]
    pub product_type: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    #[validate(length(max = 255))]
    pub seo_title: String,
    #[serde(default)]
    #[validate(length(max = 1024))]
    pub seo_description: String,
    #[serde(default)]
    #[validate(length(max = 3), nested)]
    pub options: Vec<OptionInput>,
    #[validate(length(min = 1, max = 100), nested)]
    pub variants: Vec<VariantInput>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize, Validate, ToSchema)]
pub struct ProductPatch {
    #[validate(length(min = 1, max = 255))]
    pub handle: Option<String>,
    #[validate(length(min = 1, max = 255))]
    pub title: Option<String>,
    pub description: Option<String>,
    pub status: Option<ProductStatus>,
    pub vendor: Option<String>,
    pub product_type: Option<String>,
    pub tags: Option<Vec<String>>,
    #[validate(length(max = 255))]
    pub seo_title: Option<String>,
    #[validate(length(max = 1024))]
    pub seo_description: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Validate, ToSchema)]
pub struct VariantPatch {
    pub title: Option<String>,
    /// `""` clears it.
    #[validate(length(max = 128))]
    pub sku: Option<String>,
    /// `""` clears it.
    pub barcode: Option<String>,
    #[validate(range(min = 0))]
    pub price_minor: Option<i64>,
    /// `0` clears the compare-at price.
    #[validate(range(min = 0))]
    pub compare_at_minor: Option<i64>,
    #[validate(range(min = 0))]
    pub weight_g: Option<i32>,
    pub track_inventory: Option<bool>,
    pub allow_backorder: Option<bool>,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow, ToSchema)]
pub struct Collection {
    pub id: Uuid,
    pub handle: String,
    pub title: String,
    pub description: String,
    pub published: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// Storefront collection page: the collection plus its first page of products.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct CollectionDetail {
    #[serde(flatten)]
    pub collection: Collection,
    /// First page of active products in admin-set position order (same shape as `/products` items).
    pub products: Vec<Product>,
    /// Pass as `after` to `/products?collection={handle}` for the next page; `null` at the end.
    pub products_next: Option<Uuid>,
}

#[derive(Debug, Clone, Default, Deserialize, utoipa::IntoParams)]
pub struct CollectionDetailQuery {
    /// Products to embed (1–250, default 50).
    pub limit: Option<i64>,
}

#[derive(Debug, Clone, Deserialize, Validate, ToSchema)]
pub struct CollectionInput {
    #[validate(length(min = 1, max = 255))]
    pub handle: Option<String>,
    #[validate(length(min = 1, max = 255))]
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub published: bool,
}

/// Keyset page: `after` = last seen id. Order: id (uuid v7 → creation order), or collection position
/// when `collection` is set.
#[derive(Debug, Clone, Default, Deserialize, utoipa::IntoParams)]
pub struct ProductQuery {
    pub limit: Option<i64>,
    pub after: Option<Uuid>,
    pub status: Option<ProductStatus>,
    /// Search: full-text (English stemming, websearch syntax: `"exact phrase"`, `-not`, `or`) over
    /// title, tags and description, plus case-insensitive substring of title or variant SKU.
    pub q: Option<String>,
    /// Collection handle; results then follow the collection's admin-set position.
    pub collection: Option<String>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Page<T> {
    pub items: Vec<T>,
    /// Pass as `after` for the next page; `null` at the end.
    pub next: Option<Uuid>,
}

/// Product image. Additive in Product JSON (`media`), ordered by position.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Media {
    pub id: Uuid,
    pub url: String,
    pub alt: String,
    pub width: i32,
    pub height: i32,
    /// Bounded-size rendition (default 400 px box).
    pub thumbnail_url: String,
}

/// What the API stores after validating + uploading the bytes.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct NewMedia {
    pub id: Uuid,
    pub alt: String,
    pub content_type: String,
    pub byte_size: i32,
    pub width: i32,
    pub height: i32,
    pub key: String,
    pub url: String,
    pub thumb_key: String,
    pub thumb_url: String,
}

impl NewMedia {
    /// The same image under another id: every key and URL names the id, so a copy gets its own objects.
    #[must_use]
    pub fn renamed(&self, id: Uuid) -> Self {
        let (old, new) = (self.id.to_string(), id.to_string());
        Self {
            id,
            key: self.key.replace(&old, &new),
            url: self.url.replace(&old, &new),
            thumb_key: self.thumb_key.replace(&old, &new),
            thumb_url: self.thumb_url.replace(&old, &new),
            ..self.clone()
        }
    }
}
