//! Sending without losing or duplicating mail.
//!
//! ```text
//!  create draft --> save PendingSend --> send that draft --> sent
//!                                             |
//!                              timeout / crash / lost reply
//!                                             v
//!   draft unchanged ---> Retry (same draft)      draft edited ---> EditedElsewhere (ask)
//!   draft gone, sent copy found ---> Sent        neither found --> Unconfirmed (ask)
//! ```
//! Nothing here resends by itself, and a message is only ever sent through its one draft.

use crate::gmail::{Gmail, Message};
use crate::{Error, Result};
use serde::{Deserialize, Serialize};

/// Carried by every email Kite sends, so the sent copy can be recognised. Random, no personal data.
pub const SEND_ID_HEADER: &str = "X-Kite-Send-Id";

/// Must be saved locally before sending.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PendingSend {
    pub send_id: String,
    pub draft_id: String,
    /// Gmail changes this whenever the draft is edited.
    pub draft_message_id: String,
    pub thread_id: String,
}

#[derive(Debug, PartialEq)]
pub enum Recovery {
    Retry,
    Sent { message_id: String },
    EditedElsewhere,
    Unconfirmed,
}

pub fn new_send_id() -> String {
    format!("{:032x}", rand::random::<u128>())
}

/// `email` must already contain the `SEND_ID_HEADER` header with this `send_id`.
pub async fn prepare(gmail: &Gmail, email: &[u8], send_id: &str, thread: Option<&str>) -> Result<PendingSend> {
    let draft = gmail.create_draft(email, thread).await?;
    Ok(PendingSend {
        send_id: send_id.into(),
        draft_id: draft.id,
        draft_message_id: draft.message.id,
        thread_id: draft.message.thread_id,
    })
}

/// Works out what happened to a send whose result never arrived.
pub async fn recover(gmail: &Gmail, pending: &PendingSend) -> Result<Recovery> {
    match gmail.draft(&pending.draft_id).await {
        Ok(d) if d.message.id == pending.draft_message_id => return Ok(Recovery::Retry),
        Ok(_) => return Ok(Recovery::EditedElsewhere),
        Err(Error::NotFound) => {}
        Err(e) => return Err(e),
    }
    let messages = match gmail.thread_headers(&pending.thread_id, SEND_ID_HEADER).await {
        Ok(messages) => messages,
        Err(Error::NotFound) => vec![],
        Err(e) => return Err(e),
    };
    Ok(messages
        .into_iter()
        .find(|m| is_sent_copy(m, &pending.send_id))
        .map_or(Recovery::Unconfirmed, |m| Recovery::Sent { message_id: m.id }))
}

fn is_sent_copy(message: &Message, send_id: &str) -> bool {
    message.label_ids.iter().any(|l| l == "SENT") && message.header(SEND_ID_HEADER) == Some(send_id)
}
