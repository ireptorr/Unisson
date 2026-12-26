//! Jetons gardés par le système : Gestionnaire d'identification sur Windows,
//! Trousseau sur macOS. Ailleurs (développement), un dossier lisible par son seul propriétaire.

use std::path::Path;

pub struct Secrets(backend::Backend);

impl Secrets {
    pub fn new(data: &Path) -> Self {
        Self(backend::Backend::new(data))
    }

    pub fn load(&self, name: &str) -> Option<String> {
        self.0.load(name).unwrap_or_else(|error| {
            tracing::error!(%error, "secret illisible");
            None
        })
    }

    pub fn save(&self, name: &str, value: &str) {
        if let Err(error) = self.0.save(name, value) {
            tracing::error!(%error, "secret non enregistré, il faudra se reconnecter au prochain lancement");
        }
    }

    pub fn forget(&self, name: &str) {
        if let Err(error) = self.0.forget(name) {
            tracing::error!(%error, "secret non effacé");
        }
    }
}

#[cfg(any(windows, target_os = "macos"))]
mod backend {
    use std::path::Path;

    use keyring::{Entry, Error, Result};

    const SERVICE: &str = "Unisson";

    pub struct Backend;

    impl Backend {
        pub fn new(_data: &Path) -> Self {
            Self
        }

        pub fn load(&self, name: &str) -> Result<Option<String>> {
            match Entry::new(SERVICE, name)?.get_password() {
                Ok(value) => Ok(Some(value)),
                Err(Error::NoEntry) => Ok(None),
                Err(error) => Err(error),
            }
        }

        pub fn save(&self, name: &str, value: &str) -> Result<()> {
            Entry::new(SERVICE, name)?.set_password(value)
        }

        pub fn forget(&self, name: &str) -> Result<()> {
            match Entry::new(SERVICE, name)?.delete_credential() {
                Ok(()) | Err(Error::NoEntry) => Ok(()),
                Err(error) => Err(error),
            }
        }
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
mod backend {
    use std::fs::{self, DirBuilder, OpenOptions};
    use std::io::{ErrorKind, Result, Write as _};
    use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _};
    use std::path::{Path, PathBuf};

    use crate::random;

    pub struct Backend(PathBuf);

    impl Backend {
        pub fn new(data: &Path) -> Self {
            Self(data.join("secrets"))
        }

        fn file(&self, name: &str) -> PathBuf {
            self.0.join(random::digest(name))
        }

        pub fn load(&self, name: &str) -> Result<Option<String>> {
            match fs::read_to_string(self.file(name)) {
                Ok(value) => Ok(Some(value)),
                Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
                Err(error) => Err(error),
            }
        }

        pub fn save(&self, name: &str, value: &str) -> Result<()> {
            DirBuilder::new().recursive(true).mode(0o700).create(&self.0)?;
            OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(self.file(name))?.write_all(value.as_bytes())
        }

        pub fn forget(&self, name: &str) -> Result<()> {
            match fs::remove_file(self.file(name)) {
                Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
                _ => Ok(()),
            }
        }
    }
}
