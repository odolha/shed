//! The bench → tab → pane tree, stable IDs, colours and tags.
//!
//! Every crate shares these types: the keeper holds the authoritative tree,
//! windows render it, and saved benches serialize it.

pub mod bookmarks;
mod color;
pub mod config;
pub mod groups;
mod ids;
pub mod links;
pub mod paths;
pub mod suites;
mod tree;

pub use color::{BenchColor, Rgb, TAG_COLORS, default_tag_color, tag_color};
pub use bookmarks::{Bookmark, BookmarkKind, MessageRole};
pub use ids::{BenchId, BookmarkId, PaneId, TabId};
pub use suites::{Suite, SuiteEdit};
pub use tree::{AccessGrant, AiActivity, AiAway, AiState, AiTab, Aliases, Draft, DraftSession, GrantFor, Bench, Held, Direction, Pane, PaneNode, PaneSetup, PaceStop, Project, ProjectLink, Queued, Rect, RemoteTab, RepoSnapshot, Shed, SpendStop, SplitDir, StoppedAgent, Tab, TabDivider, TabKind, Tag, Tool, TurnSnapshot, WindowPlace, WindowState, slug, split_rect, waiting_on};
