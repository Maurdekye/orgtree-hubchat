//! Feeds: the write path (B4, owned by the write path's seat; a placeholder
//! from B1 so that `Engine::feed_call` can route to it). Every command it does
//! not answer says `not_built`.

use serde_json::Value;

use super::engine_feeds::not_built;
use super::Engine;
use crate::Result;

impl Engine {
    /// A write-path feed command (send, react, remove, name, picture, files).
    pub(crate) async fn feed_write_call(&self, cmd: &str, _args: &Value) -> Result<Value> {
        Err(not_built(cmd))
    }
}
