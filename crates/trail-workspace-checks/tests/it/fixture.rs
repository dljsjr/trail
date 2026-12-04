use std::fs;
use std::path::{Path, PathBuf};

use cargo_metadata::{Metadata, MetadataCommand};
use tempfile::TempDir;

pub fn trail_workspace() -> Metadata {
    load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.toml"))
}

pub fn load(manifest_path: &Path) -> Metadata {
    MetadataCommand::new()
        .manifest_path(manifest_path)
        .no_deps()
        .exec()
        .unwrap_or_else(|e| panic!("cargo metadata for {}: {e}", manifest_path.display()))
}

/// A throwaway Cargo workspace laid out like Trail's: `crates/*` members.
pub struct Fixture {
    dir: TempDir,
}

impl Fixture {
    pub fn new() -> Self {
        let fixture = Fixture {
            dir: TempDir::new().expect("create fixture directory"),
        };
        fixture.write(
            "Cargo.toml",
            "[workspace]\nresolver = \"3\"\nmembers = [\"crates/*\"]\n\n[workspace.lints]\n",
        );
        fixture
    }

    pub fn write(&self, relative: &str, contents: &str) -> PathBuf {
        let path = self.dir.path().join(relative);
        fs::create_dir_all(path.parent().expect("fixture paths have a parent"))
            .expect("create fixture directory");
        fs::write(&path, contents).expect("write fixture file");
        path
    }

    /// Adds `crates/<name>` with an empty `src/lib.rs`. `layer` is the raw
    /// value of `[package.metadata.trail] layer`, or `None` to declare none.
    pub fn add_crate(&self, name: &str, layer: Option<&str>) -> CrateBuilder<'_> {
        CrateBuilder {
            fixture: self,
            name: name.to_owned(),
            binary: None,
            layer: layer.map(str::to_owned),
            lints: None,
            dependencies: Vec::new(),
            dev_dependencies: Vec::new(),
        }
    }

    pub fn metadata(&self) -> Metadata {
        load(&self.dir.path().join("Cargo.toml"))
    }
}

pub struct CrateBuilder<'a> {
    fixture: &'a Fixture,
    name: String,
    binary: Option<String>,
    layer: Option<String>,
    lints: Option<String>,
    dependencies: Vec<String>,
    dev_dependencies: Vec<String>,
}

impl CrateBuilder<'_> {
    /// Makes the crate build a binary with this name from `src/main.rs`.
    pub fn builds_binary(mut self, name: &str) -> Self {
        self.binary = Some(name.to_owned());
        self
    }

    /// Gives the manifest a `[lints]` table with the line `body`.
    pub fn lints(mut self, body: &str) -> Self {
        self.lints = Some(body.to_owned());
        self
    }

    pub fn depends_on(mut self, other: &str) -> Self {
        self.dependencies.push(other.to_owned());
        self
    }

    pub fn dev_depends_on(mut self, other: &str) -> Self {
        self.dev_dependencies.push(other.to_owned());
        self
    }

    pub fn create(self) {
        let mut manifest = format!(
            "[package]\nname = \"{}\"\nversion = \"0.0.0\"\nedition = \"2024\"\n",
            self.name
        );
        if let Some(layer) = &self.layer {
            manifest.push_str(&format!(
                "\n[package.metadata.trail]\nlayer = \"{layer}\"\n"
            ));
        }
        if let Some(binary) = &self.binary {
            manifest.push_str(&format!(
                "\n[[bin]]\nname = \"{binary}\"\npath = \"src/main.rs\"\n"
            ));
            self.fixture
                .write(&format!("crates/{}/src/main.rs", self.name), "fn main() {}");
        }
        if let Some(lints) = &self.lints {
            manifest.push_str(&format!("\n[lints]\n{lints}\n"));
        }
        for (table, names) in [
            ("dependencies", &self.dependencies),
            ("dev-dependencies", &self.dev_dependencies),
        ] {
            manifest.push_str(&format!("\n[{table}]\n"));
            for other in names {
                manifest.push_str(&format!("{other} = {{ path = \"../{other}\" }}\n"));
            }
        }
        self.fixture
            .write(&format!("crates/{}/Cargo.toml", self.name), &manifest);
        self.fixture
            .write(&format!("crates/{}/src/lib.rs", self.name), "");
    }
}
