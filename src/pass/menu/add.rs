use std::path::Path;

use anyhow::{Result, bail};

use crate::menu_utils::{FzfWrapper, HeaderBuilder, MenuItem};
use crate::ui::catppuccin::{colors, format_back_icon, format_icon_colored};
use crate::ui::nerd_font::NerdFont;
use crate::ui::preview::PreviewBuilder;

use super::super::clipboard::clipboard_otp_uri;
use super::super::dependencies::ensure_otp_dependency;
use super::super::operations::{
    generate_password_entry_with_prefix, insert_file_entry_with_prefix,
    insert_otp_entry_from_clipboard_with_prefix, insert_otp_entry_with_prefix,
    insert_password_entry_with_prefix,
};
use super::super::store::ensure_password_store_dir;
use super::super::types::{AddMenuAction, AddMenuItem, DEFAULT_PASSWORD_LENGTH};
use super::folder_picker::select_folder;

pub(crate) fn run_add_menu(current_prefix: Option<&str>) -> Result<()> {
    let store_dir = ensure_password_store_dir()?;
    let mut prefix = current_prefix
        .filter(|prefix| !prefix.is_empty())
        .map(str::to_string);

    loop {
        let clipboard_otp = clipboard_otp_uri();
        let items = build_items(clipboard_otp.is_some());

        let header = HeaderBuilder::new(NerdFont::Plus, "Add Password Store Entry")
            .subtitle("Create a new password, generated secret, OTP key, or file")
            .field("Destination", destination(prefix.as_deref()))
            .build();

        let item = match FzfWrapper::builder()
            .header(header)
            .prompt("Create")
            .responsive_layout()
            .items(items)
            .padded()
            .select_menu()?
        {
            crate::menu_utils::DialogOutcome::Submitted(item) => item,
            crate::menu_utils::DialogOutcome::Cancelled => return Ok(()),
        };

        match item.action {
            AddMenuAction::SelectFolder => {
                let start = Path::new(prefix.as_deref().unwrap_or(""));
                if let Some(folder) = select_folder(&store_dir, start)? {
                    prefix = prefix_from_folder(&folder);
                }
            }
            AddMenuAction::AddPassword => {
                insert_password_entry_with_prefix(None, prefix.as_deref())?;
                return Ok(());
            }
            AddMenuAction::GeneratePassword => {
                generate_password_entry_with_prefix(
                    None,
                    prefix.as_deref(),
                    DEFAULT_PASSWORD_LENGTH,
                )?;
                return Ok(());
            }
            AddMenuAction::AddOtp => {
                ensure_otp_dependency()?;
                insert_otp_entry_with_prefix(None, prefix.as_deref())?;
                return Ok(());
            }
            AddMenuAction::AddOtpFromClipboard => {
                let Some(otp_uri) = clipboard_otp.as_deref() else {
                    bail!("The clipboard no longer contains a valid OTP URI");
                };
                ensure_otp_dependency()?;
                insert_otp_entry_from_clipboard_with_prefix(prefix.as_deref(), otp_uri)?;
                return Ok(());
            }
            AddMenuAction::AddFile => {
                insert_file_entry_with_prefix(prefix.as_deref())?;
                return Ok(());
            }
            AddMenuAction::Back => return Ok(()),
        }
    }
}

fn destination(current_prefix: Option<&str>) -> String {
    current_prefix
        .map(|prefix| format!("/{prefix}"))
        .unwrap_or_else(|| "/".to_string())
}

fn prefix_from_folder(folder: &Path) -> Option<String> {
    let path = folder.to_string_lossy();
    (!path.is_empty()).then(|| path.into_owned())
}

fn build_items(clipboard_otp_available: bool) -> Vec<MenuItem<AddMenuItem>> {
    let mut items = vec![
        MenuItem::entry(AddMenuItem {
            key: "add-password",
            display: format!(
                "{} Add Password",
                format_icon_colored(NerdFont::Plus, colors::GREEN)
            ),
            preview: PreviewBuilder::new()
                .header(NerdFont::Plus, "Enter Password")
                .text("Create a password entry in the pass store.")
                .blank()
                .bullet("Prompts for a name")
                .bullet("Prompts for password + confirmation")
                .build(),
            action: AddMenuAction::AddPassword,
        }),
        MenuItem::entry(AddMenuItem {
            key: "generate-password",
            display: format!(
                "{} Generate Password",
                format_icon_colored(NerdFont::Refresh, colors::TEAL)
            ),
            preview: PreviewBuilder::new()
                .header(NerdFont::Refresh, "Generate Password")
                .text("Generate a 20-character password into a pass entry.")
                .blank()
                .bullet("Prompts for a name")
                .bullet("Uses `pass generate -f`")
                .build(),
            action: AddMenuAction::GeneratePassword,
        }),
        MenuItem::entry(AddMenuItem {
            key: "add-otp",
            display: format!(
                "{} Add OTP",
                format_icon_colored(NerdFont::Clock, colors::SAPPHIRE)
            ),
            preview: PreviewBuilder::new()
                .header(NerdFont::Clock, "Add OTP")
                .text("Create a standalone OTP entry using pass-otp.")
                .blank()
                .bullet("Prompts for a name")
                .bullet("Accepts only `otpauth://` URIs")
                .build(),
            action: AddMenuAction::AddOtp,
        }),
    ];

    if clipboard_otp_available {
        items.push(MenuItem::entry(AddMenuItem {
            key: "add-otp-from-clipboard",
            display: format!(
                "{} Add OTP from Clipboard",
                format_icon_colored(NerdFont::Clipboard, colors::MAUVE)
            ),
            preview: PreviewBuilder::new()
                .header(NerdFont::Clipboard, "Add OTP from Clipboard")
                .text("Use the OTP URI currently stored on your clipboard.")
                .blank()
                .bullet("The entry name is prefilled from the issuer")
                .bullet("The clipboard URI is not shown in this preview")
                .build(),
            action: AddMenuAction::AddOtpFromClipboard,
        }));
    }

    items.extend([
        MenuItem::entry(AddMenuItem {
            key: "add-file",
            display: format!(
                "{} Add File",
                format_icon_colored(NerdFont::File, colors::LAVENDER)
            ),
            preview: PreviewBuilder::new()
                .header(NerdFont::File, "Add File")
                .text("Store a file in the pass store.")
                .blank()
                .bullet("Opens the Yazi file picker")
                .bullet("Prompts for a name and suggests the source filename")
                .bullet("Adds a `.file` suffix so the entry exports instead of copying")
                .build(),
            action: AddMenuAction::AddFile,
        }),
        MenuItem::line(),
        MenuItem::entry(AddMenuItem {
            key: "select-folder",
            display: format!(
                "{} Select Folder",
                format_icon_colored(NerdFont::Folder, colors::BLUE)
            ),
            preview: PreviewBuilder::new()
                .header(NerdFont::Folder, "Select Folder")
                .text("Choose where the new entry will be stored.")
                .blank()
                .bullet("Use This Folder keeps the folder currently shown")
                .bullet("Parent Folder walks up to the store root")
                .build(),
            action: AddMenuAction::SelectFolder,
        }),
        MenuItem::entry(AddMenuItem {
            key: "back",
            display: format!("{} Back", format_back_icon()),
            preview: PreviewBuilder::new()
                .header(NerdFont::ArrowLeft, "Back")
                .text("Return to the pass browser.")
                .build(),
            action: AddMenuAction::Back,
        }),
    ]);

    items
}

#[cfg(test)]
mod tests {
    use super::*;

    fn actions(items: &[MenuItem<AddMenuItem>]) -> impl Iterator<Item = &AddMenuItem> {
        items.iter().filter_map(|item| match item {
            MenuItem::Entry(item) => Some(item),
            MenuItem::Separator(_) => None,
        })
    }

    #[test]
    fn destination_defaults_to_the_store_root() {
        assert_eq!(destination(None), "/");
    }

    #[test]
    fn destination_shows_the_current_folder() {
        assert_eq!(destination(Some("mail/work")), "/mail/work");
    }

    #[test]
    fn the_store_root_has_no_prefix() {
        assert_eq!(prefix_from_folder(Path::new("")), None);
        assert_eq!(
            prefix_from_folder(Path::new("mail/work")),
            Some("mail/work".to_string())
        );
    }

    #[test]
    fn add_menu_offers_file_entries() {
        let items = build_items(false);

        assert!(actions(&items).any(|item| matches!(item.action, AddMenuAction::AddFile)));
    }

    #[test]
    fn add_menu_only_offers_clipboard_otp_when_available() {
        let without_clipboard = build_items(false);
        assert!(
            actions(&without_clipboard)
                .all(|item| !matches!(item.action, AddMenuAction::AddOtpFromClipboard))
        );

        let with_clipboard = build_items(true);
        assert!(
            actions(&with_clipboard)
                .any(|item| matches!(item.action, AddMenuAction::AddOtpFromClipboard))
        );
    }

    #[test]
    fn select_folder_sits_above_back_after_a_separator() {
        let items = build_items(false);
        let len = items.len();

        assert!(matches!(&items[len - 3], MenuItem::Separator(_)));
        assert!(matches!(
            &items[len - 2],
            MenuItem::Entry(item) if matches!(item.action, AddMenuAction::SelectFolder)
        ));
        assert!(matches!(
            &items[len - 1],
            MenuItem::Entry(item) if matches!(item.action, AddMenuAction::Back)
        ));
    }
}
