// SPDX-License-Identifier: GPL-3.0-or-later
//! Brújula's interface on Nodalia UI. Nothing here knows about GTK or WebKit: each view is
//! drawn into an `egui::Ui` and says what the person did, and the browser carries it out.

#![forbid(unsafe_code)]

pub mod bottom;
pub mod downloads;
pub mod field;
pub mod floating;
pub mod library;
pub mod look;
pub mod menu;
pub mod notes;
pub mod sidebar;
pub mod space_editor;
pub mod spotlight;
pub mod tabbar;
pub mod top;
