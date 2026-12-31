//! A fast American mahjong engine and bot.
//!
//! [`game::play`] plays one game, [`arena`] compares players over many, and [`luck`] separates how well
//! a seat played from how well it drew.

pub mod arena;
pub mod card;
pub mod eval;
pub mod game;
pub mod luck;
pub mod outside;
pub mod policy;
pub mod rng;
pub mod search;
pub mod stats;
pub mod tiles;
