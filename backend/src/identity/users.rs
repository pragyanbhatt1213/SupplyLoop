use super::*;
#[derive(Serialize, sqlx::FromRow)]
pub(crate) struct Member {
    id: Uuid,
    email: String,
    role: String,
}
#[derive(Serialize)]
pub(crate) struct Page {
    items: Vec<Member>,
    page: i64,
    page_size: i64,
    total: i64,
}

async fn admin(db: &mut PgConnection, token: &Token) -> Result<Uuid> {
    let actor = context(db, token).await?;
    if actor.role != "admin" {
        return Err(ApiError::Forbidden);
    }
    Ok(actor.organization.id)
}

pub(crate) async fn list(pool: &PgPool, token: &Token, page: i64, page_size: i64) -> Result<Page> {
    if !(1..=1_000_000).contains(&page) || !(1..=100).contains(&page_size) {
        return Err(ApiError::Invalid);
    }
    let mut tx = pool.begin().await?;
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ")
        .execute(&mut *tx)
        .await?;
    let org = admin(&mut tx, token).await?;
    let total = sqlx::query_scalar("SELECT count(*) FROM memberships WHERE organization_id=$1")
        .bind(org)
        .fetch_one(&mut *tx)
        .await?;
    let items=sqlx::query_as("SELECT u.id,u.email,m.role FROM memberships m JOIN users u ON u.id=m.user_id WHERE m.organization_id=$1 ORDER BY u.email,u.id LIMIT $2 OFFSET $3")
        .bind(org).bind(page_size).bind((page-1)*page_size).fetch_all(&mut *tx).await?;
    tx.commit().await?;
    Ok(Page {
        items,
        page,
        page_size,
        total,
    })
}

pub(crate) async fn get(pool: &PgPool, token: &Token, id: Uuid) -> Result<Member> {
    let mut tx = pool.begin().await?;
    let actor = context(&mut tx, token).await?;
    let member=sqlx::query_as("SELECT u.id,u.email,m.role FROM memberships m JOIN users u ON u.id=m.user_id WHERE m.organization_id=$1 AND u.id=$2")
        .bind(actor.organization.id).bind(id).fetch_optional(&mut *tx).await?.ok_or(ApiError::NotFound)?;
    if actor.role != "admin" {
        return Err(ApiError::Forbidden);
    }
    tx.commit().await?;
    Ok(member)
}

pub(crate) async fn create(
    pool: &PgPool,
    token: &Token,
    address: String,
    password: String,
) -> Result<Member> {
    admin(&mut *pool.acquire().await?, token).await?;
    let email = email(&address)?;
    let hash = password::hash(password).await?;
    let mut tx = pool.begin().await?;
    let org = admin(&mut tx, token).await?;
    let id = insert_user(&mut tx, &email, &hash).await?;
    sqlx::query("INSERT INTO memberships(organization_id,user_id,role) VALUES ($1,$2,'staff')")
        .bind(org)
        .bind(id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Member {
        id,
        email,
        role: "staff".into(),
    })
}
