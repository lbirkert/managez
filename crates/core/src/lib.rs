//! Core domain types, authorization rules and provider abstractions.
//!
//! This crate is deliberately free of database and transport concerns so that
//! new providers (Proxmox VE, Docker, standalone hosts, ...) and future
//! authentication backends (OIDC, SAML, ...) can depend only on stable traits.

pub mod auth;
pub mod error;
pub mod permissions;
pub mod provider;

pub use error::CoreError;
pub use permissions::{Permission, Role};
pub use provider::{
    ConsoleKind, ConsoleSession, Provider, ProviderCapabilities, ProviderError, ProviderKind,
    Resource, ResourceAction, ResourceMetrics, ResourceState,
};
