use crate::help::err::AppErr;

pub trait CrudRepository {
    type Entity;
    type Id;

    /// Fetches a non-deleted entity by id. Returns an error if not found.
    async fn fetch_one(&self, id: Self::Id) -> Result<Self::Entity, AppErr>;

    /// Fetches a non-deleted entity by id, or returns `None` if not found.
    async fn fetch_optional(&self, id: Self::Id) -> Result<Option<Self::Entity>, AppErr>;

    /// Fetches all non-deleted entities.
    async fn fetch_all(&self) -> Result<Vec<Self::Entity>, AppErr>;

    /// Inserts an entity using bound values and returns the number of rows inserted.
    async fn insert(&self, entity: &Self::Entity) -> Result<u64, AppErr>;

    /// Updates a non-deleted entity by id. Returns the number of rows affected.
    async fn update(&self, entity: &Self::Entity) -> Result<u64, AppErr>;

    /// Soft delete: marks the row as deleted instead of removing it.
    /// Returns the number of rows affected (0 if missing or already deleted).
    async fn delete(&self, id: Self::Id) -> Result<u64, AppErr>;
}
