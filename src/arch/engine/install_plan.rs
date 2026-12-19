use std::fmt;
use std::path::{Component, Path};

use anyhow::{Context, Result, bail};

use super::{BootMode, InstallContext, Kernel, PartitioningMethod, StepId, SystemInfo};
use crate::arch::arch_linux_variant::ArchLinuxVariant;
use crate::arch::config::{BtrfsCompression, DesktopEnvironment, DisplayManager, RootFilesystem};
use crate::arch::host::InstallEnvironment;

/// Generates an inherent `as_str` for a validated string newtype.
///
/// Requires a newtype whose field 0 is the validated `String`, e.g.
/// `struct Hostname(String)`. The type carries the invariant established by
/// `parse`; this only hands the value back to execution code as a `&str`.
macro_rules! string_value {
    ($type:ty) => {
        impl $type {
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }
    };
}

/// Root of the filesystem whose `zoneinfo` database and `/etc/locale.gen` a
/// value is checked against. Production validates the running system; unit
/// tests validate a fixture so the checks stay enabled on any host instead of
/// being skipped when the host lacks those files.
fn system_root() -> std::path::PathBuf {
    #[cfg(test)]
    {
        test_system_root()
    }

    #[cfg(not(test))]
    {
        std::path::PathBuf::from("/")
    }
}

#[cfg(test)]
fn test_system_root() -> std::path::PathBuf {
    // Each test thread owns its fixture. Thread-local destruction removes it on
    // success or panic, instead of leaving a fixed path in the host's temp dir.
    thread_local! {
        static FIXTURE: tempfile::TempDir = {
            let root = tempfile::tempdir().expect("create isolated installer system fixture");
            let write = |relative: &str, contents: &str| {
                let path = root.path().join(relative);
                if let Some(parent) = path.parent() {
                    std::fs::create_dir_all(parent).expect("create installer fixture directory");
                }
                std::fs::write(path, contents).expect("write installer fixture file");
            };

            write(
                "etc/locale.gen",
                "#en_US.UTF-8 UTF-8\n#de_DE.UTF-8 UTF-8\nC.UTF-8 UTF-8\n",
            );
            for zone in ["UTC", "Europe/Berlin", "America/New_York"] {
                write(&format!("usr/share/zoneinfo/{zone}"), "");
            }

            root
        };
    }
    FIXTURE.with(|root| root.path().to_path_buf())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hostname(String);

impl Hostname {
    pub fn parse(value: &str) -> Result<Self> {
        crate::settings::definitions::system::validate_hostname(value)
            .context("invalid hostname")?;
        Ok(Self(value.to_owned()))
    }
}

string_value!(Hostname);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Username(String);

impl Username {
    pub fn parse(value: &str) -> Result<Self> {
        crate::settings::users::validate_username(value)
            .map_err(|error| anyhow::anyhow!(error.to_string()))
            .context("invalid username")?;
        if value == "root" {
            bail!("Username cannot be 'root'.")
        }
        Ok(Self(value.to_owned()))
    }
}

string_value!(Username);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConsoleKeymap(String);

impl ConsoleKeymap {
    pub fn parse(value: &str) -> Result<Self> {
        validate_relative_resource_name("console keymap", value)?;
        anyhow::ensure!(
            value.bytes().all(|byte| byte.is_ascii_alphanumeric()
                || matches!(byte, b'_' | b'-' | b'.' | b'+' | b'/')),
            "invalid console keymap {value:?}"
        );
        Ok(Self(value.to_owned()))
    }
}

string_value!(ConsoleKeymap);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Timezone(String);

impl Timezone {
    pub fn parse(value: &str) -> Result<Self> {
        validate_relative_resource_name("timezone", value)?;
        if !system_root()
            .join("usr/share/zoneinfo")
            .join(value)
            .is_file()
        {
            bail!("unknown timezone {value:?}")
        }
        Ok(Self(value.to_owned()))
    }
}

string_value!(Timezone);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocaleName(String);

impl LocaleName {
    /// The answer must be an available locale (see `CONTEXT.md`) in the
    /// target's `/etc/locale.gen`: `configure_locale` relies on that to enable
    /// an existing entry rather than appending a new one.
    pub fn parse(value: &str) -> Result<Self> {
        if value.is_empty() || value.chars().any(char::is_whitespace) {
            bail!("invalid locale {value:?}")
        }
        let locale_gen = std::fs::read_to_string(system_root().join("etc/locale.gen"))
            .context("cannot validate locale without /etc/locale.gen")?;
        if !crate::common::locale_gen::available_locales(&locale_gen)
            .iter()
            .any(|available| available == value)
        {
            bail!("locale {value:?} is not available in /etc/locale.gen")
        }
        Ok(Self(value.to_owned()))
    }
}

string_value!(LocaleName);

#[derive(Clone, PartialEq, Eq)]
pub struct LoginPassword(String);

impl LoginPassword {
    pub fn parse(value: &str) -> Result<Self> {
        validate_secret("login password", value, true)?;
        Ok(Self(value.to_owned()))
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for LoginPassword {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("LoginPassword([REDACTED])")
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct EncryptionPassword(String);

impl EncryptionPassword {
    pub fn parse(value: &str) -> Result<Self> {
        validate_secret("encryption password", value, false)?;
        Ok(Self(value.to_owned()))
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for EncryptionPassword {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("EncryptionPassword([REDACTED])")
    }
}

fn validate_relative_resource_name(label: &str, value: &str) -> Result<()> {
    if value.is_empty()
        || value.chars().any(char::is_whitespace)
        || Path::new(value)
            .components()
            .any(|component| !matches!(component, Component::Normal(_)))
    {
        bail!("invalid {label} {value:?}")
    }
    Ok(())
}

fn validate_secret(label: &str, value: &str, reject_colon: bool) -> Result<()> {
    if value.is_empty() {
        bail!("{label} cannot be empty")
    }
    if value.contains(['\n', '\r', '\0']) || (reject_colon && value.contains(':')) {
        bail!("{label} contains a character that cannot be passed safely to the target command")
    }
    Ok(())
}

/// A device path the running system reports, whatever kind of device it is.
///
/// `/` is held by a partition, an LVM mapper, or a whole disk depending on the
/// host. All three answer the same question, so this type makes no claim about
/// which — unlike [`DiskPath`] and [`PartitionPath`], which are about plan
/// targets, where the distinction decides what may be written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DevicePath(String);

impl DevicePath {
    pub fn parse(value: &str) -> Result<Self> {
        if !is_device_path(value) {
            bail!("invalid device path {value:?}; expected a device below /dev")
        }
        Ok(Self(value.to_owned()))
    }

    pub fn is(&self, path: &str) -> bool {
        self.0 == path
    }
}

string_value!(DevicePath);

/// A whole disk below `/dev`.
///
/// A path lsblk reports as a partition is refused, so a plan cannot name
/// `/dev/sda1` as the disk to partition. A path lsblk does not classify — an
/// LVM mapper, a RAID member, a ZFS pool — is accepted, because those are
/// legitimate targets and refusing them would break installs that work.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiskPath(String);

impl DiskPath {
    pub fn parse(value: &str) -> Result<Self> {
        Self::parse_with(value, &|path| {
            crate::common::blockdev::classify_device_path(path)
        })
    }

    /// Classify through an injected probe, so the disk/partition distinction is
    /// testable without a block device.
    fn parse_with(
        value: &str,
        classify: &dyn Fn(&str) -> crate::common::blockdev::DeviceKind,
    ) -> Result<Self> {
        if !is_device_path(value) {
            bail!("invalid disk path {value:?}; expected a device below /dev")
        }
        if classify(value) == crate::common::blockdev::DeviceKind::Partition {
            bail!("{value:?} is a partition; select the whole disk to partition")
        }
        Ok(Self(value.to_owned()))
    }
}

string_value!(DiskPath);

/// A partition below `/dev`.
///
/// The mirror of [`DiskPath`]: a path lsblk reports as a whole disk is
/// refused, and an unclassified path is accepted for the same reason.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartitionPath(String);

impl PartitionPath {
    pub fn parse(value: &str) -> Result<Self> {
        Self::parse_with(value, &|path| {
            crate::common::blockdev::classify_device_path(path)
        })
    }

    /// Classify through an injected probe, so the disk/partition distinction is
    /// testable without a block device.
    fn parse_with(
        value: &str,
        classify: &dyn Fn(&str) -> crate::common::blockdev::DeviceKind,
    ) -> Result<Self> {
        if !is_device_path(value) {
            bail!("invalid partition path {value:?}; expected a device below /dev")
        }
        if classify(value) == crate::common::blockdev::DeviceKind::Disk {
            bail!("{value:?} is a whole disk; select one of its partitions")
        }
        Ok(Self(value.to_owned()))
    }
}

string_value!(PartitionPath);

/// Whether `value` names something below `/dev`, written without traversal.
///
/// The component walk rejects `..` and `.` outright. These values reach `mount`,
/// `umount` and `Command::arg`, where a path that traverses out of `/dev` is a
/// way to name a file the installer never meant to touch.
fn is_device_path(value: &str) -> bool {
    let mut components = Path::new(value).components();
    matches!(components.next(), Some(Component::RootDir))
        && matches!(components.next(), Some(Component::Normal(component)) if component == "dev")
        && matches!(components.next(), Some(Component::Normal(_)))
        && components.all(|component| matches!(component, Component::Normal(_)))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DualBootSize(u64);

impl DualBootSize {
    pub fn parse(value: &str) -> Result<Self> {
        let bytes = value
            .parse::<u64>()
            .context("dual-boot size is not a byte count")?;
        if bytes < crate::arch::dualboot::MIN_DUAL_BOOT_RESIZE_BYTES {
            bail!("dual-boot requires at least 31 GiB for root and swap");
        }
        Ok(Self(bytes))
    }

    pub fn bytes(&self) -> u64 {
        self.0
    }
}

impl fmt::Display for DualBootSize {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DualBootResizeMethod {
    Auto,
    Confirmed,
}

impl DualBootResizeMethod {
    pub fn parse(value: &str) -> Result<Self> {
        match value {
            "auto" => Ok(Self::Auto),
            "confirmed" => Ok(Self::Confirmed),
            answer => bail!("invalid dual-boot resize method {answer:?}"),
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Confirmed => "confirmed",
        }
    }
}

impl fmt::Display for DualBootResizeMethod {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// A root filesystem ready to be created. Compression belongs to the btrfs
/// variant, so an ext4 filesystem with btrfs compression is unrepresentable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilesystemPlan {
    Btrfs { compression: BtrfsCompression },
    Ext4,
}

impl FilesystemPlan {
    pub fn is_btrfs(self) -> bool {
        matches!(self, Self::Btrfs { .. })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncryptionPlan {
    pub password: EncryptionPassword,
}

/// Wizard answer meaning "install into existing free space" instead of
/// resizing a partition. This is a stored value, not a display label.
pub(crate) const FREE_SPACE_ANSWER: &str = "__free_space__";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DualBootTarget {
    ExistingFreeSpace,
    ResizeAutomatically {
        partition: PartitionPath,
        desired_free_space_bytes: DualBootSize,
    },
    ResizedManually {
        partition: PartitionPath,
        desired_free_space_bytes: Option<DualBootSize>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum HomePartition {
    Format(PartitionPath),
    Keep(PartitionPath),
}

impl HomePartition {
    pub(crate) fn from_answer(answer: &str) -> Result<Option<Self>> {
        if answer == "root" {
            return Ok(None);
        }
        if let Some(path) = answer.strip_prefix("keep:") {
            return Ok(Some(Self::Keep(PartitionPath::parse(path)?)));
        }
        Ok(Some(Self::Format(PartitionPath::parse(answer)?)))
    }

    pub(crate) fn path(&self) -> &PartitionPath {
        match self {
            Self::Format(path) | Self::Keep(path) => path,
        }
    }

    pub(crate) fn description(&self) -> String {
        let action = match self {
            Self::Format(_) => "format as /home (ext4)",
            Self::Keep(_) => "keep and mount as /home",
        };
        partition_action(self.path().as_str(), action)
    }
}

pub(crate) fn partition_action(path: &str, action: &str) -> String {
    format!("{path} → {action}")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManualPartitions {
    pub root: PartitionPath,
    pub boot: PartitionPath,
    pub swap: Option<PartitionPath>,
    pub(crate) home: Option<HomePartition>,
}

/// The mutually exclusive storage operations available to the installer.
/// Every variant contains all values required by that operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoragePlan {
    Automatic {
        disk: DiskPath,
        filesystem: FilesystemPlan,
        encryption: Option<EncryptionPlan>,
    },
    DualBoot {
        disk: DiskPath,
        filesystem: FilesystemPlan,
        target: DualBootTarget,
    },
    Manual {
        disk: DiskPath,
        filesystem: FilesystemPlan,
        partitions: ManualPartitions,
    },
}

impl StoragePlan {
    pub(crate) fn keeps_home(&self) -> bool {
        matches!(self, Self::Manual { partitions, .. } if matches!(partitions.home, Some(HomePartition::Keep(_))))
    }

    pub fn disk(&self) -> &DiskPath {
        match self {
            Self::Automatic { disk, .. }
            | Self::DualBoot { disk, .. }
            | Self::Manual { disk, .. } => disk,
        }
    }

    pub fn filesystem(&self) -> FilesystemPlan {
        match self {
            Self::Automatic { filesystem, .. }
            | Self::DualBoot { filesystem, .. }
            | Self::Manual { filesystem, .. } => *filesystem,
        }
    }

    pub fn encryption(&self) -> Option<&EncryptionPlan> {
        match self {
            Self::Automatic { encryption, .. } => encryption.as_ref(),
            Self::DualBoot { .. } | Self::Manual { .. } => None,
        }
    }
}

/// Desktop and session answers shared by an install plan and `ins arch setup`.
///
/// Both flows read the same steps with the same rules and defaults; keeping the
/// parse in one place is what stops their answers from drifting apart.
/// `autologin_default` is the one legitimate difference: a fresh encrypted
/// install turns autologin on, while setup (which never asks about disk
/// encryption) leaves it off.
#[derive(Debug, Clone, Copy)]
pub struct SessionAnswers {
    pub desktop: DesktopEnvironment,
    pub(super) display_manager: DisplayManager,
    pub(in crate::arch) use_plymouth: bool,
    autologin: bool,
    pub(super) use_xorg: bool,
    pub minimal_mode: bool,
}

impl SessionAnswers {
    pub fn graphical(self) -> bool {
        !self.minimal_mode && self.desktop.requires_display_manager()
    }

    pub fn effective_display_manager(self) -> DisplayManager {
        if self.graphical() {
            self.display_manager
        } else {
            DisplayManager::None
        }
    }

    pub fn autologin_enabled(self) -> bool {
        self.effective_display_manager() != DisplayManager::None && self.autologin
    }

    pub fn xorg_enabled(self) -> bool {
        self.graphical() && (self.use_xorg || self.display_manager == DisplayManager::Lightdm)
    }

    pub fn plymouth_enabled(self, variant: ArchLinuxVariant) -> bool {
        !self.minimal_mode && self.use_plymouth && variant.supports_plymouth_configuration()
    }

    pub fn from_context(context: &InstallContext, autologin_default: bool) -> Result<Self> {
        let desktop = context
            .get_answer(&StepId::DesktopEnvironment)
            .map(|answer| {
                DesktopEnvironment::try_from_answer(answer)
                    .with_context(|| format!("invalid desktop environment {answer:?}"))
            })
            .transpose()?
            .unwrap_or(DesktopEnvironment::DEFAULT);
        let display_manager = context
            .get_answer(&StepId::DisplayManager)
            .map(|answer| {
                DisplayManager::try_from_answer(answer)
                    .with_context(|| format!("invalid display manager {answer:?}"))
            })
            .transpose()?
            .unwrap_or(DisplayManager::DEFAULT);

        Ok(Self {
            desktop,
            display_manager,
            use_plymouth: context.bool_answer(StepId::UsePlymouth)?.unwrap_or(true),
            autologin: context
                .bool_answer(StepId::Autologin)?
                .unwrap_or(autologin_default),
            use_xorg: context.bool_answer(StepId::UseXorg)?.unwrap_or(false),
            minimal_mode: context.bool_answer(StepId::MinimalMode)?.unwrap_or(false),
        })
    }
}

/// Validated choices and detected facts used to resolve execution decisions.
///
/// Unlike wizard state, this contains no missing required answers and encodes
/// mutually exclusive installation shapes through enums.
#[derive(Debug, Clone)]
pub(crate) struct InstallInputs {
    pub system_info: SystemInfo,
    /// Where the installer runs and how the target relates to it. Resolved
    /// from the machine, not from an answer: the execution layer's guards
    /// must not be steerable by a hand-edited configuration.
    pub environment: InstallEnvironment,
    /// The distribution and init system the plan targets. Resolved from the
    /// machine for the same reason as `environment`.
    pub linux_variant: ArchLinuxVariant,
    pub storage: StoragePlan,
    pub hostname: Hostname,
    pub username: Username,
    pub password: LoginPassword,
    pub keymap: ConsoleKeymap,
    pub console_font: crate::common::console_font::ConsoleFont,
    pub timezone: Timezone,
    pub locale: LocaleName,
    pub mirror_region: Option<String>,
    pub kernel: Kernel,
    pub session: SessionAnswers,
}

/// Immutable installation decisions. Only construction can resolve compatibility.
#[derive(Debug, Clone)]
pub struct InstallPlan {
    system_info: SystemInfo,
    environment: InstallEnvironment,
    linux_variant: ArchLinuxVariant,
    storage: StoragePlan,
    hostname: Hostname,
    username: Username,
    password: LoginPassword,
    keymap: ConsoleKeymap,
    console_font: crate::common::console_font::ConsoleFont,
    timezone: Timezone,
    locale: LocaleName,
    mirror_region: Option<String>,
    kernel: Kernel,
    session: SessionAnswers,
    setup: super::system_configuration::SystemConfiguration,
    initramfs: super::system_configuration::InitramfsConfiguration,
    base_packages: Vec<String>,
    standard_packages: Vec<String>,
}

impl TryFrom<&InstallContext> for InstallPlan {
    type Error = anyhow::Error;

    fn try_from(context: &InstallContext) -> Result<Self> {
        let linux_variant =
            ArchLinuxVariant::detect().context("could not detect the installation variant")?;
        Self::from_context(context, linux_variant)
    }
}

impl InstallPlan {
    pub(crate) fn from_imported_config(
        steps: &[Box<dyn super::WizardStep>],
        context: &InstallContext,
    ) -> Result<Self> {
        super::validate_imported_context(steps, context).context("Invalid configuration")?;
        let plan = if !crate::arch::execution::is_chroot()
            && crate::arch::host::HostProfile::detect()?
                == crate::arch::host::HostProfile::ForeignDistro
        {
            // Real execution on these hosts enters an Arch bootstrap first.
            Self::from_context(context, ArchLinuxVariant::Arch)
        } else {
            Self::try_from(context)
        };
        plan.context("Incomplete or inconsistent installation plan")
    }

    fn from_context(context: &InstallContext, linux_variant: ArchLinuxVariant) -> Result<Self> {
        let required = |id| {
            context
                .get_answer(&id)
                .map(String::as_str)
                .with_context(|| format!("missing required answer {id:?}"))
        };
        let disk = DiskPath::parse(required(StepId::Disk)?)?;
        let filesystem = match context.get_answer(&StepId::RootFilesystem) {
            Some(answer) => RootFilesystem::try_from_answer(answer)
                .with_context(|| format!("invalid root filesystem {answer:?}"))?,
            None => RootFilesystem::DEFAULT,
        };
        let filesystem = match filesystem {
            RootFilesystem::Btrfs => {
                let compression = match context.get_answer(&StepId::BtrfsCompression) {
                    Some(answer) => BtrfsCompression::try_from_answer(answer)
                        .with_context(|| format!("invalid btrfs compression {answer:?}"))?,
                    None => BtrfsCompression::DEFAULT,
                };
                FilesystemPlan::Btrfs { compression }
            }
            RootFilesystem::Ext4 => FilesystemPlan::Ext4,
        };

        // Resolved before `disk` moves into the storage plan below.
        let environment = InstallEnvironment::detect(&disk);
        let partitioning = context.require_partitioning_method()?;
        let storage = match partitioning {
            PartitioningMethod::Automatic => {
                let use_encryption = context.require_bool_answer(StepId::UseEncryption)?;
                let encryption = use_encryption
                    .then(|| {
                        required(StepId::EncryptionPassword).and_then(|password| {
                            Ok(EncryptionPlan {
                                password: EncryptionPassword::parse(password)?,
                            })
                        })
                    })
                    .transpose()?;

                StoragePlan::Automatic {
                    disk,
                    filesystem,
                    encryption,
                }
            }
            PartitioningMethod::DualBoot => {
                if context.bool_answer(StepId::UseEncryption)?.unwrap_or(false) {
                    bail!("dual-boot partitioning cannot use automatic disk encryption")
                }
                let selected = required(StepId::DualBootPartition)?;
                let target = if selected == FREE_SPACE_ANSWER {
                    DualBootTarget::ExistingFreeSpace
                } else {
                    let partition = PartitionPath::parse(selected)?;
                    match DualBootResizeMethod::parse(required(StepId::DualBootInstructions)?)? {
                        DualBootResizeMethod::Auto => {
                            let desired_free_space_bytes =
                                DualBootSize::parse(required(StepId::DualBootSize)?)?;
                            DualBootTarget::ResizeAutomatically {
                                partition,
                                desired_free_space_bytes,
                            }
                        }
                        DualBootResizeMethod::Confirmed => DualBootTarget::ResizedManually {
                            partition,
                            desired_free_space_bytes: context
                                .get_answer(&StepId::DualBootSize)
                                .map(|size| DualBootSize::parse(size))
                                .transpose()?,
                        },
                    }
                };
                StoragePlan::DualBoot {
                    disk,
                    filesystem,
                    target,
                }
            }
            PartitioningMethod::Manual => {
                if context.bool_answer(StepId::UseEncryption)?.unwrap_or(false) {
                    bail!("manual partitioning cannot use automatic disk encryption")
                }
                StoragePlan::Manual {
                    disk,
                    filesystem,
                    partitions: ManualPartitions {
                        root: PartitionPath::parse(required(StepId::RootPartition)?)?,
                        boot: PartitionPath::parse(required(StepId::BootPartition)?)?,
                        swap: context
                            .get_answer(&StepId::SwapPartition)
                            .map(|value| PartitionPath::parse(value))
                            .transpose()?,
                        home: context
                            .get_answer(&StepId::HomePartition)
                            .map(|value| HomePartition::from_answer(value))
                            .transpose()?
                            .flatten(),
                    },
                }
            }
        };

        let kernel = context.kernel()?;
        // With automatic encryption the boot passphrase already authenticates
        // the user, so autologin is the default rather than an extra prompt.
        let encryption_implies_autologin = matches!(
            storage,
            StoragePlan::Automatic {
                encryption: Some(_),
                ..
            }
        );
        let session = SessionAnswers::from_context(context, encryption_implies_autologin)?;

        Ok(Self::resolve(InstallInputs {
            system_info: context.system_info.clone(),
            environment,
            linux_variant,
            storage,
            hostname: Hostname::parse(required(StepId::Hostname)?)?,
            username: Username::parse(required(StepId::Username)?)?,
            password: LoginPassword::parse(required(StepId::Password)?)?,
            keymap: ConsoleKeymap::parse(required(StepId::Keymap)?)?,
            console_font: crate::common::console_font::ConsoleFont::parse(
                context
                    .get_answer(&StepId::ConsoleFont)
                    .map(String::as_str)
                    .unwrap_or(crate::common::console_font::DEFAULT_NAME),
            )?,
            timezone: Timezone::parse(required(StepId::Timezone)?)?,
            locale: LocaleName::parse(required(StepId::Locale)?)?,
            mirror_region: context
                .get_answer(&StepId::MirrorRegion)
                .filter(|_| !linux_variant.is_artix())
                .cloned(),
            kernel,
            session,
        }))
    }
}

impl InstallPlan {
    fn resolve(inputs: InstallInputs) -> Self {
        let setup = super::system_configuration::SystemConfiguration::resolve(
            inputs.linux_variant,
            &inputs.session,
            &inputs.system_info,
        );
        let initramfs = super::system_configuration::InitramfsConfiguration::resolve(
            &inputs,
            setup.plymouth().copied(),
        );
        let base_packages = super::packages::base_packages(&inputs);
        let standard_packages = super::packages::standard_packages(&inputs, &setup, &initramfs);
        Self {
            system_info: inputs.system_info,
            environment: inputs.environment,
            linux_variant: inputs.linux_variant,
            storage: inputs.storage,
            hostname: inputs.hostname,
            username: inputs.username,
            password: inputs.password,
            keymap: inputs.keymap,
            console_font: inputs.console_font,
            timezone: inputs.timezone,
            locale: inputs.locale,
            mirror_region: inputs.mirror_region,
            kernel: inputs.kernel,
            session: inputs.session,
            setup,
            initramfs,
            base_packages,
            standard_packages,
        }
    }

    pub fn system_info(&self) -> &SystemInfo {
        &self.system_info
    }
    pub fn environment(&self) -> InstallEnvironment {
        self.environment
    }
    pub fn linux_variant(&self) -> ArchLinuxVariant {
        self.linux_variant
    }
    pub fn storage(&self) -> &StoragePlan {
        &self.storage
    }
    pub fn hostname(&self) -> &Hostname {
        &self.hostname
    }
    pub fn username(&self) -> &Username {
        &self.username
    }
    pub fn password(&self) -> &LoginPassword {
        &self.password
    }
    pub fn keymap(&self) -> &ConsoleKeymap {
        &self.keymap
    }
    pub fn console_font(&self) -> &crate::common::console_font::ConsoleFont {
        &self.console_font
    }
    pub fn timezone(&self) -> &Timezone {
        &self.timezone
    }
    pub fn locale(&self) -> &LocaleName {
        &self.locale
    }
    pub fn mirror_region(&self) -> &Option<String> {
        &self.mirror_region
    }
    pub fn kernel(&self) -> Kernel {
        self.kernel
    }
    /// The parsed session choices. `setup` holds the configuration resolved
    /// from these; consumers that need effective behavior should prefer it.
    pub fn session(&self) -> SessionAnswers {
        self.session
    }
    pub fn minimal_mode(&self) -> bool {
        self.session.minimal_mode
    }

    pub fn setup(&self) -> &super::system_configuration::SystemConfiguration {
        &self.setup
    }
    pub fn initramfs(&self) -> &super::system_configuration::InitramfsConfiguration {
        &self.initramfs
    }
    pub fn base_packages(&self) -> &[String] {
        &self.base_packages
    }
    pub fn standard_packages(&self) -> &[String] {
        &self.standard_packages
    }

    #[cfg(test)]
    pub(crate) fn with_test_inputs(self, edit: impl FnOnce(&mut InstallInputs)) -> Self {
        let mut inputs = InstallInputs {
            system_info: self.system_info,
            environment: self.environment,
            linux_variant: self.linux_variant,
            storage: self.storage,
            hostname: self.hostname,
            username: self.username,
            password: self.password,
            keymap: self.keymap,
            console_font: self.console_font,
            timezone: self.timezone,
            locale: self.locale,
            mirror_region: self.mirror_region,
            kernel: self.kernel,
            session: self.session,
        };
        edit(&mut inputs);
        Self::resolve(inputs)
    }

    pub fn boot_mode(&self) -> &BootMode {
        &self.system_info.boot_mode
    }
}

#[cfg(test)]
pub(crate) fn test_install_plan() -> InstallPlan {
    InstallPlan::resolve(InstallInputs {
        system_info: SystemInfo {
            boot_mode: BootMode::UEFI64,
            ..SystemInfo::default()
        },
        environment: InstallEnvironment::new(crate::arch::host::HostProfile::LiveIso, None),
        linux_variant: ArchLinuxVariant::Arch,
        storage: StoragePlan::Automatic {
            disk: DiskPath("/dev/test-disk".to_owned()),
            filesystem: FilesystemPlan::Ext4,
            encryption: None,
        },
        hostname: Hostname::parse("test-host").unwrap(),
        username: Username::parse("test-user").unwrap(),
        password: LoginPassword::parse("test-password").unwrap(),
        keymap: ConsoleKeymap::parse("us").unwrap(),
        console_font: crate::common::console_font::ConsoleFont::default(),
        timezone: Timezone::parse("UTC").unwrap(),
        locale: LocaleName::parse("en_US.UTF-8").unwrap(),
        mirror_region: None,
        kernel: Kernel::Linux,
        session: SessionAnswers {
            desktop: DesktopEnvironment::Tty,
            display_manager: DisplayManager::Gdm,
            use_plymouth: false,
            autologin: false,
            use_xorg: false,
            minimal_mode: false,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn console_keymaps_accept_names_and_reject_shell_syntax() {
        for name in [
            "us",
            "de-latin1",
            "mac-fr_CH-latin1",
            "i386/qwerty/us",
            "foo+bar",
        ] {
            assert!(ConsoleKeymap::parse(name).is_ok(), "{name}");
        }
        for name in [
            "$(printf${IFS}injected)",
            "`id`",
            "us\"",
            "us;id",
            "us\\",
            "../us",
            "/us",
        ] {
            assert!(ConsoleKeymap::parse(name).is_err(), "{name}");
        }
    }

    fn required_context(partitioning: &str) -> InstallContext {
        let mut context = InstallContext::new();
        for (id, answer) in [
            (StepId::Disk, "/dev/sda"),
            (StepId::PartitioningMethod, partitioning),
            (StepId::Hostname, "instant-test"),
            (StepId::Username, "tester"),
            (StepId::Password, "correct horse battery staple"),
            (StepId::Keymap, "us"),
            (StepId::Timezone, "UTC"),
            (StepId::Locale, "en_US.UTF-8"),
            (StepId::UseEncryption, "no"),
        ] {
            context.set_answer(id, answer.to_owned());
        }
        context
    }

    #[test]
    fn console_font_defaults_for_old_answers_and_validates_new_answers() {
        let mut context = required_context("automatic");
        assert_eq!(
            InstallPlan::from_context(&context, ArchLinuxVariant::Arch)
                .unwrap()
                .console_font()
                .name(),
            "default8x16"
        );
        context.set_answer(StepId::ConsoleFont, "sun12x22".to_string());
        assert_eq!(
            InstallPlan::from_context(&context, ArchLinuxVariant::Arch)
                .unwrap()
                .console_font()
                .name(),
            "sun12x22"
        );
        context.set_answer(StepId::ConsoleFont, "../font".to_string());
        assert!(InstallPlan::from_context(&context, ArchLinuxVariant::Arch).is_err());
    }

    #[test]
    fn btrfs_plan_owns_its_compression() {
        let mut context = required_context("automatic");
        context.set_answer(StepId::RootFilesystem, "btrfs".to_owned());
        context.set_answer(StepId::BtrfsCompression, "lzo".to_owned());

        let plan = InstallPlan::from_context(&context, ArchLinuxVariant::Arch).unwrap();

        assert_eq!(
            plan.storage().filesystem(),
            FilesystemPlan::Btrfs {
                compression: BtrfsCompression::Lzo
            }
        );
    }

    #[test]
    fn ext4_plan_cannot_carry_btrfs_compression() {
        let mut context = required_context("automatic");
        context.set_answer(StepId::RootFilesystem, "ext4".to_owned());
        context.set_answer(StepId::BtrfsCompression, "zlib".to_owned());

        let plan = InstallPlan::from_context(&context, ArchLinuxVariant::Arch).unwrap();

        assert_eq!(plan.storage().filesystem(), FilesystemPlan::Ext4);
    }

    #[test]
    fn manual_plan_requires_structurally_complete_partitions() {
        let context = required_context("manual");
        let error = InstallPlan::from_context(&context, ArchLinuxVariant::Arch).unwrap_err();
        assert!(error.to_string().contains("RootPartition"));

        let mut context = context;
        context.set_answer(StepId::RootPartition, "/dev/sda2".to_owned());
        context.set_answer(StepId::BootPartition, "/dev/sda1".to_owned());
        let plan = InstallPlan::from_context(&context, ArchLinuxVariant::Arch).unwrap();
        assert!(matches!(plan.storage(), StoragePlan::Manual { .. }));
    }

    #[test]
    fn manual_home_answers_remain_compatible_and_require_explicit_reuse() {
        let mut context = required_context("manual");
        context.set_answer(StepId::RootPartition, "/dev/sda2".to_owned());
        context.set_answer(StepId::BootPartition, "/dev/sda1".to_owned());
        let partition = PartitionPath::parse("/dev/sda3").unwrap();

        for (answer, expected) in [
            (None, None),
            (Some("root"), None),
            (
                Some("/dev/sda3"),
                Some(HomePartition::Format(partition.clone())),
            ),
            (Some("keep:/dev/sda3"), Some(HomePartition::Keep(partition))),
        ] {
            if let Some(answer) = answer {
                context.set_answer(StepId::HomePartition, answer.to_owned());
            }
            let plan = InstallPlan::from_context(&context, ArchLinuxVariant::Arch).unwrap();
            let StoragePlan::Manual { partitions, .. } = plan.storage() else {
                panic!("Expected a manual storage plan");
            };
            assert_eq!(partitions.home, expected);
        }
    }

    #[test]
    fn display_labels_are_not_accepted_as_partitioning_values() {
        let context = required_context("Automatic (Erase Disk)");
        let error = InstallPlan::from_context(&context, ArchLinuxVariant::Arch).unwrap_err();
        assert!(error.to_string().contains("invalid partitioning method"));
    }

    #[test]
    fn encryption_cannot_leak_into_dual_boot() {
        let mut context = required_context("dual_boot");
        context.set_answer(StepId::UseEncryption, "yes".to_owned());
        context.set_answer(StepId::EncryptionPassword, "secret".to_owned());
        context.set_answer(StepId::DualBootPartition, FREE_SPACE_ANSWER.to_owned());

        let error = InstallPlan::from_context(&context, ArchLinuxVariant::Arch).unwrap_err();
        assert!(error.to_string().contains("dual-boot"));
    }

    #[test]
    fn automatic_plan_requires_an_explicit_encryption_choice() {
        let mut context = required_context("automatic");
        context.answers.remove(&StepId::UseEncryption);

        let error = InstallPlan::from_context(&context, ArchLinuxVariant::Arch).unwrap_err();
        assert!(error.to_string().contains("UseEncryption"));
    }

    #[test]
    fn validated_scalars_reject_unsafe_or_unknown_values() {
        assert!(Hostname::parse("-bad-hostname").is_err());
        assert!(Username::parse("root").is_err());
        assert!(ConsoleKeymap::parse("../etc/passwd").is_err());
        assert!(Timezone::parse("../etc/passwd").is_err());
        // The zoneinfo and locale.gen checks run against the test fixture, so
        // unknown values are still rejected without depending on the host.
        assert!(Timezone::parse("Not/AZone").is_err());
        assert!(LocaleName::parse("not_a_real_LOCALE.UTF-8").is_err());
        assert!(LoginPassword::parse("safe\nroot:changed").is_err());
        assert!(LoginPassword::parse("contains:delimiter").is_err());
        assert!(EncryptionPassword::parse("").is_err());
        assert!(DiskPath::parse("/dev/../etc/passwd").is_err());
        assert!(PartitionPath::parse("/dev/sda1/../sda2").is_err());
        assert!(DiskPath::parse("overlay").is_err());
        assert!(PartitionPath::parse("tmpfs").is_err());
        assert!(DualBootSize::parse("not-a-number").is_err());
        assert!(DualBootSize::parse("0").is_err());
        assert!(DualBootSize::parse("53687091200").is_ok());
        assert!(DualBootResizeMethod::parse("invalid").is_err());
        assert!(DualBootResizeMethod::parse("auto").is_ok());
        assert!(DualBootResizeMethod::parse("confirmed").is_ok());
    }

    #[test]
    fn a_disk_path_refuses_a_partition_and_a_partition_path_refuses_a_disk() {
        use crate::common::blockdev::DeviceKind;

        let partition = |_: &str| DeviceKind::Partition;
        let disk = |_: &str| DeviceKind::Disk;

        // A partition is not something you can write a partition table to.
        let error = DiskPath::parse_with("/dev/sda1", &partition).unwrap_err();
        assert!(error.to_string().contains("is a partition"), "{error}");

        // Nor is a whole disk a mountable root.
        let error = PartitionPath::parse_with("/dev/sda", &disk).unwrap_err();
        assert!(error.to_string().contains("is a whole disk"), "{error}");

        // Each accepts the other side's failure case.
        assert!(DiskPath::parse_with("/dev/sda", &disk).is_ok());
        assert!(PartitionPath::parse_with("/dev/sda1", &partition).is_ok());
    }

    #[test]
    fn an_unclassified_device_is_accepted_by_both() {
        use crate::common::blockdev::DeviceKind;

        // LVM mappers, RAID members and ZFS pools are not something lsblk
        // reports as a disk or a partition. They are legitimate install
        // targets, and refusing them would break installs that work today.
        let unknown = |_: &str| DeviceKind::Unknown;
        assert!(DiskPath::parse_with("/dev/mapper/vg-root", &unknown).is_ok());
        assert!(PartitionPath::parse_with("/dev/mapper/vg-root", &unknown).is_ok());
    }

    #[test]
    fn the_device_kind_check_still_rejects_traversal() {
        use crate::common::blockdev::DeviceKind;

        // Classification happens after the path shape check, so a traversal is
        // refused even when the probe would call it a disk.
        let disk = |_: &str| DeviceKind::Disk;
        assert!(DiskPath::parse_with("/dev/../etc/passwd", &disk).is_err());
    }

    #[test]
    fn system_backed_checks_consult_the_test_fixture() {
        // `Timezone::parse` and `LocaleName::parse` check the thread-local
        // fixture root in test builds. If that seam stopped working, a zone
        // from the host's zoneinfo (e.g. Pacific/Auckland) would be accepted.
        assert!(Timezone::parse("UTC").is_ok());
        assert!(Timezone::parse("Pacific/Auckland").is_err());
        assert!(LocaleName::parse("de_DE.UTF-8").is_ok());
    }

    #[test]
    fn secret_debug_output_is_redacted() {
        let login = LoginPassword::parse("login-secret").unwrap();
        let encryption = EncryptionPassword::parse("encryption-secret").unwrap();

        assert!(!format!("{login:?}").contains("login-secret"));
        assert!(!format!("{encryption:?}").contains("encryption-secret"));
    }

    #[test]
    fn the_plan_carries_the_resolved_environment_not_an_answer() {
        // No `INS_HOST_ENV` here, so this resolves from the machine running
        // the tests; the point is that the plan always has a value.
        let plan =
            InstallPlan::from_context(&required_context("automatic"), ArchLinuxVariant::Arch)
                .unwrap();
        assert!(
            plan.environment().target().is_some()
                || plan.environment().may_probe_for_existing_install()
        );
        assert!(!plan.environment().host().label().is_empty());
    }

    #[test]
    fn plan_normalization_discards_unsupported_answers() {
        use crate::arch::arch_linux_variant::ArtixInitSystem;
        let mut context = required_context("automatic");
        context.set_answer(StepId::UsePlymouth, "yes".to_string());
        context.set_answer(StepId::MirrorRegion, "Europe/Berlin".to_string());
        let artix =
            InstallPlan::from_context(&context, ArchLinuxVariant::Artix(ArtixInitSystem::OpenRC))
                .unwrap();
        assert!(artix.initramfs().plymouth().is_none());
        assert!(artix.mirror_region().is_none());
        let arch = InstallPlan::from_context(&context, ArchLinuxVariant::Arch).unwrap();
        assert!(arch.initramfs().plymouth().is_some());
        assert_eq!(arch.mirror_region().as_deref(), Some("Europe/Berlin"));
    }

    #[test]
    fn the_environment_is_derived_from_the_disk_not_from_an_answer() {
        // The disk answer is the only input that shapes the relation, and the
        // resulting environment must equal a fresh resolution for that disk:
        // there is no answer that could declare "this disk is a different
        // disk from the running system".
        let mut context = required_context("automatic");
        context.set_answer(StepId::Disk, "/dev/sdb".to_string());
        let plan = InstallPlan::from_context(&context, ArchLinuxVariant::Arch).unwrap();
        assert_eq!(plan.storage().disk().as_str(), "/dev/sdb");
        assert_eq!(
            plan.environment(),
            InstallEnvironment::detect(&DiskPath::parse("/dev/sdb").unwrap())
        );
    }

    #[test]
    fn re_resolving_test_inputs_keeps_raw_session_choices() {
        let plan = test_install_plan()
            .with_test_inputs(|inputs| {
                inputs.linux_variant = ArchLinuxVariant::Artix(
                    crate::arch::arch_linux_variant::ArtixInitSystem::OpenRC,
                );
                inputs.session.use_plymouth = true;
            })
            .with_test_inputs(|inputs| {
                inputs.session.desktop = DesktopEnvironment::Sway;
            });

        assert!(plan.session().use_plymouth);
        assert!(plan.setup().plymouth().is_none());
    }
}
