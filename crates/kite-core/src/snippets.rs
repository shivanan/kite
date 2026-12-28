//! Text you use often, with blanks such as `{first name}` to fill in.

use crate::email_html::clean_outgoing;
use crate::store::Store;
use crate::{Error, Result};
use rusqlite::params;
use serde::Serialize;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Snippet {
    pub id: i64,
    pub name: String,
    pub html: String,
}

impl Store {
    pub fn snippets(&self) -> Result<Vec<Snippet>> {
        let db = self.read();
        let mut query = db.prepare_cached("SELECT id, name, html FROM snippets ORDER BY name COLLATE NOCASE")?;
        let rows = query.query_map([], |r| Ok(Snippet { id: r.get(0)?, name: r.get(1)?, html: r.get(2)? }))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Adds a snippet, or changes the one with this ID.
    pub fn save_snippet(&self, id: Option<i64>, name: &str, html: &str) -> Result<()> {
        let name = name.trim();
        if name.is_empty() {
            return Err(Error::Unusable("Give the snippet a name."));
        }
        let html = clean_outgoing(html);
        self.write(|tx| {
            let taken = tx.prepare("SELECT 1 FROM snippets WHERE name=? COLLATE NOCASE AND id IS NOT ?")?.exists(params![name, id])?;
            if taken {
                return Err(Error::Unusable("Another snippet has that name."));
            }
            tx.execute("INSERT INTO snippets(id, name, html) VALUES(?,?,?) ON CONFLICT(id) DO UPDATE SET name=excluded.name, html=excluded.html",
                params![id, name, html])?;
            Ok(())
        })
    }

    pub fn delete_snippet(&self, id: i64) -> Result<()> {
        self.write(|tx| Ok(tx.execute("DELETE FROM snippets WHERE id=?", [id]).map(|_| ())?))
    }
}
