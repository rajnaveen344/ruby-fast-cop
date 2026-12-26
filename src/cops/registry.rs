//! Cop auto-registration via the `inventory` crate.
//!
//! Each cop file registers itself once, at the bottom:
//!
//! ```ignore
//! crate::register_cop!("Lint/Debugger", |_cfg| Some(Box::new(Debugger::new())));
//! ```
//!
//! For cops with configuration, the factory closure reads raw YAML off the
//! `Config` and builds the cop:
//!
//! ```ignore
//! crate::register_cop!("Lint/AssignmentInCondition", |cfg| {
//!     let allow = cfg.get_cop_config("Lint/AssignmentInCondition")
//!         .and_then(|c| c.allow_safe_assignment).unwrap_or(true);
//!     Some(Box::new(AssignmentInCondition::new(allow)))
//! });
//! ```
//!
//! The registry replaces the ~5000-LOC `build_cops_from_config` +
//! `build_single_cop` in `lib.rs` and the `all()` list in `cops/mod.rs`.
//! Adding a cop now touches only one file.

use crate::config::Config;
use crate::cops::Cop;

/// One entry per cop, collected at link-time by `inventory`.
pub struct Registration {
    pub name: &'static str,
    /// Factory: given full config, produce a configured cop (or `None` if
    /// the cop decides to opt out based on config).
    pub factory: fn(&Config) -> Option<Box<dyn Cop>>,
}

inventory::collect!(Registration);

/// Build all enabled cops from a config. Replaces `build_cops_from_config`.
#[cfg(not(fuzzing))]
pub fn build_from_config(config: &Config) -> Vec<Box<dyn Cop>> {
    inventory::iter::<Registration>
        .into_iter()
        .filter(|r| config.is_cop_enabled(r.name))
        .filter_map(|r| (r.factory)(config))
        .collect()
}

#[cfg(fuzzing)]
pub fn build_from_config(config: &Config) -> Vec<Box<dyn Cop>> {
    fuzz_registrations()
        .into_iter()
        .filter(|registration| config.is_cop_enabled(registration.name))
        .filter_map(|registration| (registration.factory)(config))
        .collect()
}

/// Build cops using CLI-style `--only` / `--except` selectors.
///
/// `--only` is explicit selection, so it bypasses default enabled/pending
/// gating while still passing the full config to each cop factory.
#[cfg(not(fuzzing))]
pub fn build_from_config_filtered(
    config: &Config,
    only: Option<&[String]>,
    except: &[String],
) -> Vec<Box<dyn Cop>> {
    inventory::iter::<Registration>
        .into_iter()
        .filter(|r| match only {
            Some(selectors) => selectors
                .iter()
                .any(|selector| name_matches(selector, r.name)),
            None => config.is_cop_enabled(r.name),
        })
        .filter(|r| !except.iter().any(|selector| name_matches(selector, r.name)))
        .filter_map(|r| (r.factory)(config))
        .collect()
}

#[cfg(fuzzing)]
pub fn build_from_config_filtered(
    config: &Config,
    only: Option<&[String]>,
    except: &[String],
) -> Vec<Box<dyn Cop>> {
    fuzz_registrations()
        .into_iter()
        .filter(|registration| match only {
            Some(selectors) => selectors
                .iter()
                .any(|selector| name_matches(selector, registration.name)),
            None => config.is_cop_enabled(registration.name),
        })
        .filter(|registration| {
            !except
                .iter()
                .any(|selector| name_matches(selector, registration.name))
        })
        .filter_map(|registration| (registration.factory)(config))
        .collect()
}

/// Build a single cop by name. Replaces `build_single_cop`.
#[cfg(not(fuzzing))]
pub fn build_one(name: &str, config: &Config) -> Option<Box<dyn Cop>> {
    inventory::iter::<Registration>
        .into_iter()
        .find(|r| r.name == name)
        .and_then(|r| (r.factory)(config))
}

#[cfg(fuzzing)]
pub fn build_one(name: &str, config: &Config) -> Option<Box<dyn Cop>> {
    fuzz_registrations()
        .into_iter()
        .find(|registration| registration.name == name)
        .and_then(|registration| (registration.factory)(config))
}

/// Return true when a cop is implemented in the Rust registry.
#[cfg(not(fuzzing))]
pub fn is_registered(name: &str) -> bool {
    inventory::iter::<Registration>
        .into_iter()
        .any(|r| r.name == name)
}

#[cfg(fuzzing)]
pub fn is_registered(name: &str) -> bool {
    fuzz_registrations()
        .into_iter()
        .any(|registration| registration.name == name)
}

/// Return every implemented cop name in stable order.
#[cfg(not(fuzzing))]
pub fn registered_names() -> Vec<&'static str> {
    let mut names: Vec<_> = inventory::iter::<Registration>
        .into_iter()
        .map(|r| r.name)
        .collect();
    names.sort_unstable();
    names
}

#[cfg(fuzzing)]
pub fn registered_names() -> Vec<&'static str> {
    let mut names = fuzz_registrations()
        .into_iter()
        .map(|registration| registration.name)
        .collect::<Vec<_>>();
    names.sort_unstable();
    names
}

/// Return true if `selector` addresses a full cop name, department, or short name.
pub fn name_matches(selector: &str, cop_name: &str) -> bool {
    selector == cop_name
        || (!selector.contains('/') && cop_name.starts_with(&format!("{selector}/")))
        || cop_name.rsplit('/').next() == Some(selector)
}

/// Build every registered cop with default config (no enable/disable filter).
/// Replaces `cops::all()`.
#[cfg(not(fuzzing))]
pub fn all_with_defaults() -> Vec<Box<dyn Cop>> {
    let empty = Config::default();
    inventory::iter::<Registration>
        .into_iter()
        .filter_map(|r| (r.factory)(&empty))
        .collect()
}

/// Registration macro. See module docs for usage.
#[cfg(not(fuzzing))]
#[macro_export]
macro_rules! register_cop {
    ($name:literal, $factory:expr) => {
        inventory::submit! {
            $crate::cops::registry::Registration {
                name: $name,
                factory: $factory,
            }
        }
    };
}

/// Cargo-fuzz enables dead stripping on Apple platforms, which is incompatible
/// with inventory constructors. Expose the same registration as an ordinary
/// function; the generated fuzz registry calls one function per cop module.
#[cfg(fuzzing)]
#[macro_export]
macro_rules! register_cop {
    ($name:literal, $factory:expr) => {
        pub(crate) fn fuzz_registration() -> $crate::cops::registry::Registration {
            $crate::cops::registry::Registration {
                name: $name,
                factory: $factory,
            }
        }
    };
}

#[cfg(fuzzing)]
fn fuzz_registrations() -> Vec<Registration> {
    let mut registrations = Vec::with_capacity(606);
    super::bundler::fuzz_registrations(&mut registrations);
    super::gemspec::fuzz_registrations(&mut registrations);
    super::layout::fuzz_registrations(&mut registrations);
    super::lint::fuzz_registrations(&mut registrations);
    super::metrics::fuzz_registrations(&mut registrations);
    super::migration::fuzz_registrations(&mut registrations);
    super::naming::fuzz_registrations(&mut registrations);
    super::security::fuzz_registrations(&mut registrations);
    super::style::fuzz_registrations(&mut registrations);
    assert_eq!(
        registrations.len(),
        606,
        "fuzz registry must contain every cop"
    );
    registrations
}

#[cfg(fuzzing)]
pub fn all_with_defaults() -> Vec<Box<dyn Cop>> {
    let empty = Config::default();
    fuzz_registrations()
        .into_iter()
        .filter_map(|registration| (registration.factory)(&empty))
        .collect()
}

/// Pairs `register_cop!` with a `Self::NAME` const so the cop's name literal
/// lives in exactly one place. Inside `impl Cop for X { fn name() }` use
/// `Self::NAME`; the factory closure also gets the literal at compile time.
///
/// ```ignore
/// cop_meta!(RedundantParentheses, "Style/RedundantParentheses", |cfg| {
///     Some(Box::new(RedundantParentheses::with_config(...)))
/// });
/// ```
#[macro_export]
macro_rules! cop_meta {
    ($Ty:ty, $name:literal, $factory:expr) => {
        impl $Ty {
            pub const NAME: &'static str = $name;
        }
        $crate::register_cop!($name, $factory);
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_finds_migrated_cops() {
        // These cops are migrated to register_cop! below. As migration
        // proceeds, add more assertions here.
        let all: Vec<&str> = inventory::iter::<Registration>
            .into_iter()
            .map(|r| r.name)
            .collect();
        assert!(
            all.contains(&"Lint/Debugger"),
            "Lint/Debugger missing from registry"
        );
        assert!(
            all.contains(&"Style/RedundantFreeze"),
            "Style/RedundantFreeze missing"
        );
    }

    #[test]
    fn build_from_config_respects_enabled_flag() {
        use crate::config::{Config, CopConfig};

        let mut cfg = Config::default();
        let mut cop_config = CopConfig::default();
        cop_config.enabled = Some(false);
        cfg.cops.insert("Lint/Debugger".to_string(), cop_config);
        let cops = build_from_config(&cfg);
        assert!(
            cops.iter().all(|c| c.name() != "Lint/Debugger"),
            "disabled cop should not be built"
        );
    }

    #[test]
    fn build_one_returns_configured_cop() {
        let cfg = Config::default();
        let cop = build_one("Lint/Debugger", &cfg);
        assert!(cop.is_some(), "Lint/Debugger should be buildable");
        assert_eq!(cop.unwrap().name(), "Lint/Debugger");
    }
}
