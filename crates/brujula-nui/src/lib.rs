// SPDX-License-Identifier: GPL-3.0-or-later
//! Brújula's interface on Nodalia UI. Nothing here knows about GTK or WebKit: each view is
//! drawn into an `egui::Ui` and says what the person did, and the browser carries it out.

#![forbid(unsafe_code)]

pub mod assistant;
pub mod bottom;
pub mod card;
pub mod colors;
pub mod dialog;
pub mod downloads;
pub mod extensions;
pub mod field;
pub mod find;
pub mod floating;
pub mod folder_editor;
pub mod library;
pub mod look;
pub mod menu;
pub mod notes;
pub mod notice;
pub mod picklist;
pub mod progress;
pub mod sidebar;
pub mod space_editor;
pub mod spotlight;
pub mod tabbar;
pub mod tip;
pub mod titlebar;
pub mod top;
pub mod who;
