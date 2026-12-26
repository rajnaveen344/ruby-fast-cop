use std::env;
use std::fs;
use std::path::{Path, PathBuf};

const DEPARTMENTS: &[&str] = &[
    "bundler",
    "gemspec",
    "layout",
    "lint",
    "metrics",
    "migration",
    "naming",
    "security",
    "style",
];

fn main() {
    println!("cargo::rustc-check-cfg=cfg(fuzzing)");
    println!("cargo::rerun-if-changed=src/cops");

    let output_dir = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR is set by Cargo"));
    for department in DEPARTMENTS {
        generate_department_registry(department, &output_dir);
    }
}

fn generate_department_registry(department: &str, output_dir: &Path) {
    let directory = Path::new("src/cops").join(department);
    let mut modules = fs::read_dir(&directory)
        .unwrap_or_else(|error| panic!("failed to read {}: {error}", directory.display()))
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "rs"))
        .filter(|path| path.file_stem().is_some_and(|stem| stem != "mod"))
        .filter(|path| {
            let source = fs::read_to_string(path)
                .unwrap_or_else(|error| panic!("failed to read {}: {error}", path.display()));
            source.contains("crate::register_cop!") || source.contains("crate::cop_meta!")
        })
        .map(|path| {
            path.file_stem()
                .expect("Rust source has a file stem")
                .to_string_lossy()
                .into_owned()
        })
        .collect::<Vec<_>>();
    modules.sort_unstable();

    let mut generated = String::from(
        "pub(crate) fn fuzz_registrations(\n    registrations: &mut Vec<super::registry::Registration>,\n) {\n",
    );
    for module in modules {
        generated.push_str("    registrations.push(");
        generated.push_str(&module);
        generated.push_str("::fuzz_registration());\n");
    }
    generated.push_str("}\n");

    fs::write(
        output_dir.join(format!("fuzz_registry_{department}.rs")),
        generated,
    )
    .unwrap_or_else(|error| panic!("failed to write {department} fuzz registry: {error}"));
}
