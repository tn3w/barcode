mod fact;
mod gtin;
mod shards;

pub use fact::{Fact, Field, Source};
pub use gtin::Gtin;
pub use shards::{SHARDS, ShardWriter, read_shard};
