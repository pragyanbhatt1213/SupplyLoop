use super::*;

pub const PASSWORD_VARS: [&str; 4] = [
    "DEMO_FASHION_ADMIN_PASSWORD",
    "DEMO_FASHION_STAFF_PASSWORD",
    "DEMO_FLEET_ADMIN_PASSWORD",
    "DEMO_FLEET_STAFF_PASSWORD",
];

// Fixed IDs make reruns unambiguous even if a user has registered a similar organization name.
pub async fn seed_demo(
    pool: &PgPool,
    passwords: [String; 4],
) -> std::result::Result<(), &'static str> {
    let accounts = [
        ("Loom Lane Fashion", "admin@loomlane.example", "admin"),
        ("Loom Lane Fashion", "staff@loomlane.example", "staff"),
        (
            "Juniper Fleet Workshop",
            "admin@juniperfleet.example",
            "admin",
        ),
        (
            "Juniper Fleet Workshop",
            "staff@juniperfleet.example",
            "staff",
        ),
    ];
    if passwords
        .iter()
        .collect::<std::collections::HashSet<_>>()
        .len()
        != 4
    {
        return Err("supply four distinct demo passwords");
    }
    let mut hashes = Vec::new();
    for value in passwords {
        hashes.push(password::hash(value).await.map_err(
            |_| "each demo password must be 12 to 256 bytes and hashing must be available",
        )?);
    }
    let mut tx = pool
        .begin()
        .await
        .map_err(|_| "cannot start seed transaction")?;
    const FAIL: &str = "demo identity conflict or database failure; seed rolled back";
    for (i, ((name, address, role), hash)) in accounts.into_iter().zip(hashes).enumerate() {
        let org = Uuid::from_u128(0x8c401015_8131_412e_9810_000000000000 + (i / 2) as u128);
        let user = Uuid::from_u128(0x7a29744d_c0dd_4392_8091_000000000000 + i as u128);
        sqlx::query("INSERT INTO organizations(id,name) VALUES($1,$2) ON CONFLICT(id) DO NOTHING")
            .bind(org)
            .bind(name)
            .execute(&mut *tx)
            .await
            .map_err(|_| FAIL)?;
        let added = sqlx::query(
            "INSERT INTO users(id,email,password_hash) VALUES($1,$2,$3) ON CONFLICT(id) DO NOTHING",
        )
        .bind(user)
        .bind(address)
        .bind(hash)
        .execute(&mut *tx)
        .await
        .map_err(|_| FAIL)?;
        if added.rows_affected() == 1 {
            sqlx::query("INSERT INTO memberships(organization_id,user_id,role) VALUES($1,$2,$3)")
                .bind(org)
                .bind(user)
                .bind(role)
                .execute(&mut *tx)
                .await
                .map_err(|_| FAIL)?;
        }
        let matches:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM memberships m JOIN users u ON u.id=m.user_id JOIN organizations o ON o.id=m.organization_id WHERE o.id=$1 AND o.name=$2 AND u.id=$3 AND u.email=$4 AND m.role=$5)").bind(org).bind(name).bind(user).bind(address).bind(role).fetch_one(&mut *tx).await.map_err(|_|FAIL)?;
        if !matches {
            return Err(FAIL);
        }
    }
    tx.commit().await.map_err(|_| FAIL)
}
