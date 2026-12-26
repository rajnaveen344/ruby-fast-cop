#[cfg(fuzzing)]
include!(concat!(env!("OUT_DIR"), "/fuzz_registry_migration.rs"));

mod department_name;

pub use department_name::DepartmentName;
