//! Owner-scoped, reversible library management. The caller locks the workspace.
use super::*;
use sqlx::{Postgres, Transaction};
type Tx<'a> = Transaction<'a, Postgres>;

pub(super) async fn removed(tx: &mut Tx<'_>, user: Uuid) -> Result<Vec<Value>> {
    Ok(sqlx::query_scalar(
        "SELECT jsonb_build_object('id',k.id,'title',k.name,'removed',l.removed_at,
                'management_version',l.management_version,
                'count',(SELECT count(*) FROM items WHERE kb=k.id AND NOT deleted))
         FROM personal_libraries l JOIN knowledge_bases k ON k.id=l.kb
         JOIN workspaces w ON w.id=l.workspace
         JOIN knowledge_base_permissions p ON p.kb_id=k.id AND p.user_id=w.owner_id
         WHERE w.owner_id=$1 AND p.can_manage AND p.can_read AND l.removed_at IS NOT NULL
         ORDER BY l.removed_at DESC",
    )
    .bind(user)
    .fetch_all(&mut **tx)
    .await?)
}

fn details(v: &Value) -> Result<(&str, &str)> {
    let title = v["title"].as_str().unwrap_or_default().trim();
    let description = v["description"].as_str().unwrap_or_default().trim();
    ensure!(
        (1..=100).contains(&title.chars().count()) && description.chars().count() <= 500,
        "input: 请填写知识库名称（最多 100 字）和不超过 500 字的简介"
    );
    Ok((title, description))
}

pub(super) async fn change(
    tx: &mut Tx<'_>,
    user: Uuid,
    workspace: Uuid,
    op: &str,
    v: &Value,
) -> Result<Value> {
    let kb = if op == "create_library" {
        let (title, _) = details(v)?;
        commands::library(tx, user, workspace, title).await?
    } else {
        let kb = commands::uuid(v, "kb")?;
        let expected = commands::uuid(v, "expected")?;
        let restored = op == "restore_library";
        // Deleted libraries are purposely absent from personal_access.
        let updated = sqlx::query(
            "UPDATE personal_libraries l SET management_version=gen_random_uuid(),
                settings_revision=gen_random_uuid(),
                removed_at=CASE WHEN $5 THEN now() ELSE NULL END
             FROM knowledge_base_permissions p
             WHERE l.kb=$1 AND l.workspace=$2 AND p.kb_id=l.kb AND p.user_id=$3
               AND p.can_manage AND p.can_read AND l.management_version=$4
               AND (l.removed_at IS NOT NULL)=$6",
        )
        .bind(kb)
        .bind(workspace)
        .bind(user)
        .bind(expected)
        .bind(op == "delete_library")
        .bind(restored)
        .execute(&mut **tx)
        .await?;
        ensure!(
            updated.rows_affected() == 1,
            "input: 知识库已更改或没有管理权限，请刷新后重试"
        );
        kb
    };
    if matches!(op, "create_library" | "update_library") {
        let (title, description) = details(v)?;
        sqlx::query("UPDATE knowledge_bases SET name=$2,description=$3 WHERE id=$1")
            .bind(kb)
            .bind(title)
            .bind(description)
            .execute(&mut **tx)
            .await?;
    }
    Ok(json!({"kb":kb}))
}
