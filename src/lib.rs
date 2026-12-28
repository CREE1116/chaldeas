//! A port of Chaldea's battle simulator ("Laplace"), kept function by function next to the Dart
//! original, so names follow the original instead of Rust style.
#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]

pub mod action;
pub mod ai;
pub mod battle;
pub mod board;
pub mod buff;
pub mod card;
pub mod damage;
pub mod enums;
pub mod exec;
pub mod fast;
pub mod ffi;
pub mod funcs;
pub mod gamedata;
pub mod indiv;
pub mod quest;
pub mod setup;
pub mod skill;
pub mod state;
pub mod svt;
pub mod vals;
pub mod valsrc;

#[global_allocator]
static ALLOC: fast::Reuse = fast::Reuse;
