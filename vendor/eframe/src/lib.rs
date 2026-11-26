//! `eframe` for HarmonyOS.
//!
//! The desktop crate needs a window, an event loop and a graphics context; on
//! HarmonyOS all three come from the native ability layer (an XComponent
//! surface and the ArkUI event callbacks), so this crate re-exports the
//! published `eframe` unchanged everywhere else and provides the same API,
//! backed by EGL + OpenGL ES and `egui_glow`, on `target_env = "ohos"`.

#[cfg(not(target_env = "ohos"))]
pub use eframe_upstream::*;

#[cfg(target_env = "ohos")]
mod ohos;

#[cfg(target_env = "ohos")]
pub use ohos::*;
