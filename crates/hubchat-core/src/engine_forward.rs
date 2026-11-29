//! Forwarding a stored message to another chat (forward.rs,
//! docs/question-cards.md). RED: the entry points only.
use super::*;
use crate::forward::ForwardCheck;

impl Engine {
    pub fn forward_check(&self, ids: &[String]) -> Result<Vec<ForwardCheck>> {
        Ok(ids.iter().map(|id| ForwardCheck { id: id.clone(), refused: None, bytes: 0, files: vec![] }).collect())
    }

    pub async fn forward(&self, id: &str, peer: &str, source: &str) -> Result<()> {
        let _ = (id, peer, source, self.store.body_whole(source)?);
        let _ = crate::engine::source_len(self.host.as_ref(), "");
        Err(Error::Invalid("forwarding is not built yet".into()))
    }
}
