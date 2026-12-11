use std::path::PathBuf;

/// One skill of the pack (D99): a folder `skills/<name>/` whose `SKILL.md` the provider loads
/// when the task justifies it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skill {
    /// Name of the skill and of its folder.
    pub name: String,
    /// When the task justifies loading it (the `description` of the front matter).
    pub description: String,
    /// The whole `SKILL.md`, verbatim: front matter included, because it is the provider's format.
    pub content: String,
}

/// Why the skills cannot be read or installed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SkillError {
    /// A skill of the pack is malformed.
    #[error("skill pack: {0}")]
    Invalid(String),
    /// A path of the install is refused or a write failed.
    #[error("skills install: {0}")]
    Install(String),
}

/// Port to the skill pack: the skills compiled into the Fogón build; read-only.
pub trait SkillPack: Send + Sync {
    /// Every skill of the pack, in a stable order.
    ///
    /// # Errors
    /// [`SkillError::Invalid`] when a skill is malformed.
    fn skills(&self) -> Result<Vec<Skill>, SkillError>;
}

/// What an install did in one provider configuration directory.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SkillInstallReport {
    /// The `SKILL.md` files written.
    pub written: Vec<PathBuf>,
    /// The skill folders removed because Fogón had installed them and the pack no longer has them.
    pub removed: Vec<PathBuf>,
}

/// Port to a provider's native skill directory.
pub trait SkillInstaller {
    /// Makes the skills of `config_dir` (the provider's configuration directory) exactly the
    /// pack's: writes each one, removes the ones Fogón installed earlier that are gone from the
    /// pack, and leaves every other skill alone. Running it again changes nothing.
    ///
    /// # Errors
    /// [`SkillError::Install`] when a path is refused or a write fails.
    fn install(
        &self,
        config_dir: &std::path::Path,
        skills: &[Skill],
    ) -> Result<SkillInstallReport, SkillError>;
}

/// Installs the pack's skills into each configuration directory.
///
/// # Errors
/// [`SkillError`] when the pack is invalid or an install fails.
pub fn install_skills(
    pack: &dyn SkillPack,
    installer: &dyn SkillInstaller,
    config_dirs: &[PathBuf],
) -> Result<Vec<SkillInstallReport>, SkillError> {
    let skills = pack.skills()?;
    config_dirs
        .iter()
        .map(|dir| installer.install(dir, &skills))
        .collect()
}
