#[cfg(feature = "desktop")]
pub mod desktop;
#[cfg_attr(not(any(feature = "desktop", test)), allow(dead_code))]
mod crypto;
pub mod domain;
mod duplicates;
#[cfg(any(feature = "desktop", test))]
mod export;
pub mod intake;
pub mod jobs;
#[cfg(any(feature = "desktop", test))]
#[cfg_attr(all(test, not(feature = "desktop")), allow(dead_code))]
pub mod licensing;
pub mod medinet;
pub mod models;
#[cfg(all(windows, any(feature = "desktop", test)))]
mod remember_vault;
#[cfg(any(feature = "desktop", test))]
mod retry_export;
pub mod store;
pub mod templates;
#[cfg(any(feature = "desktop", test))]
mod updates;
