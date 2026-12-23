//! The domain: what a path names ([`model`]), how its name is read ([`parser`]), which record it matches
//! ([`matching`], [`episode_group`]), what the providers know of it ([`metadata_service`]) and how the library names it
//! ([`naming`]).

pub mod episode_group;
pub mod matching;
pub mod metadata_service;
pub mod model;
pub mod naming;
pub mod parser;
