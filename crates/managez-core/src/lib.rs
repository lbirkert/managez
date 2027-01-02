//! Core domain types, authorization rules and provider abstractions.
//!
//! This crate is deliberately free of database and transport concerns so that
//! new providers (Proxmox VE, Docker, standalone hosts, ...) and future
//! authentication backends (OIDC, SAML, ...) can depend only on stable traits.

pub mod agent;
pub mod auth;
pub mod error;
pub mod id;
pub mod permissions;
pub mod provider;

/// Build version (`<crate-version>+<commit-hash>`) embedded at compile time.
pub const BUILD_VERSION: &str = env!("MANAGEZ_BUILD_VERSION");

pub use agent::{
    AGENT_PROTOCOL_VERSION, AgentAction, AgentMetrics, AgentToServer,
    DEFAULT_HEARTBEAT_INTERVAL_SECS, DockerContainerConfig, DockerImage, EnrollmentRequest,
    EnrollmentResponse, FileEntry, HostInfo, NetworkDevice, NetworkService, ResourcePort,
    ServerToAgent, StorageDevice, VirtualResource, VirtualizationInfoField, VirtualizationProvider,
    VirtualizationSnapshot,
};
pub use error::CoreError;
pub use id::{Snowflake, next_id, short_suffix};
pub use permissions::{
    Permission, PermissionRule, RuleEffect, effective_permissions, resolve_permissions,
};
pub use provider::{
    ConsoleKind, ConsoleSession, Provider, ProviderCapabilities, ProviderError, ProviderKind,
    Resource, ResourceAction, ResourceMetrics, ResourceState,
};
