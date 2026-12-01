#![cfg_attr(not(feature = "std"), no_std)]
extern crate alloc;

// `num-traits` is only used by widget.rs in no_std builds (software float math).
// Mark it as used on std builds so `unused_dependencies` doesn't warn.
#[cfg(feature = "std")]
use num_traits as _;

pub mod model;
pub mod widget;

// Re-export the widget so other crates can access it directly at the root level
pub use widget::WireframeWidget;
