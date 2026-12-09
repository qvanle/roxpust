//! Doc slugs: made from the title, unique in the project, and kept after a rename so old links redirect. Current and
//! old slugs share one table and one key, so they never clash.
use sqlx::PgConnection;
use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;
use uuid::Uuid;

const MAX: usize = 60;
/// The words after `/docs/` that name lists, not docs.
const RESERVED: [&str; 4] = ["tree", "recent", "expanded", "archived"];

/// "Kế hoạch Q1 / 2027" is `ke-hoach-q1-2027`: Vietnamese marks are dropped, and đ becomes d.
pub fn of(title: &str) -> String {
    let plain: String = title
        .replace('đ', "d")
        .replace('Đ', "D")
        .nfd()
        .filter(|c| !is_combining_mark(*c))
        .collect::<String>()
        .to_lowercase();
    let words: Vec<&str> = plain
        .split(|c: char| !(c.is_ascii_lowercase() || c.is_ascii_digit()))
        .filter(|w| !w.is_empty())
        .collect();
    let mut slug = words.join("-");
    cut(&mut slug, MAX);
    if slug.is_empty() { "doc".into() } else { slug }
}

/// Slugs are ASCII, so a byte is a character.
fn cut(slug: &mut String, length: usize) {
    if slug.len() > length {
        slug.truncate(length);
        slug.truncate(slug.trim_end_matches('-').len());
    }
}

fn numbered(base: &str, n: u32) -> String {
    let suffix = format!("-{n}");
    let mut slug = base.to_string();
    cut(&mut slug, MAX - suffix.len());
    slug + &suffix
}

/// Gives the doc a current slug from its title: its own old slug comes back, a taken one gets -2, -3, …
pub async fn assign(db: &mut PgConnection, project: Uuid, doc: Uuid, title: &str) -> Result<(), sqlx::Error> {
    let base = of(title);
    // two docs made at once must not both find a slug free: one at a time per project, until the transaction ends
    sqlx::query("select pg_advisory_xact_lock(hashtextextended('doc-slugs:' || $1::text, 0))")
        .bind(project)
        .execute(&mut *db)
        .await?;
    let current = current(&mut *db, doc).await?;
    if current.as_deref() == Some(base.as_str()) {
        return Ok(());
    }
    let mut slug = base.clone();
    let mut n = 2;
    loop {
        let holder = find(&mut *db, project, &slug).await?;
        if !RESERVED.contains(&slug.as_str()) && holder.is_none_or(|(held_by, _)| held_by == doc) {
            break;
        }
        slug = numbered(&base, n);
        n += 1;
    }
    if current.as_deref() == Some(slug.as_str()) {
        return Ok(());
    }
    sqlx::query("update doc_slugs set is_current = false where doc_id = $1 and is_current")
        .bind(doc)
        .execute(&mut *db)
        .await?;
    sqlx::query(
        "insert into doc_slugs (project_id, slug, doc_id, is_current) values ($1, $2::citext, $3, true)
         on conflict (project_id, slug) do update set is_current = true",
    )
    .bind(project)
    .bind(slug)
    .bind(doc)
    .execute(db)
    .await?;
    Ok(())
}

pub async fn current(db: &mut PgConnection, doc: Uuid) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar("select slug::text from doc_slugs where doc_id = $1 and is_current")
        .bind(doc)
        .fetch_optional(db)
        .await
}

/// A slug, current or old, to its doc and whether it is the current one.
pub async fn find(db: &mut PgConnection, project: Uuid, slug: &str) -> Result<Option<(Uuid, bool)>, sqlx::Error> {
    sqlx::query_as("select doc_id, is_current from doc_slugs where project_id = $1 and slug = $2::citext")
        .bind(project)
        .bind(slug)
        .fetch_optional(db)
        .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_titles() {
        assert_eq!(of("Kế hoạch Q1 / 2027"), "ke-hoach-q1-2027");
        assert_eq!(of("Đội ngũ"), "doi-ngu");
        assert_eq!(of("  ..  "), "doc");
        assert_eq!(of(&"ab ".repeat(40)).len(), 59);
        assert_eq!(numbered(&"a".repeat(60), 12), format!("{}-12", "a".repeat(57)));
    }
}
