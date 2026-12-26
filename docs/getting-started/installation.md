# Installation

Pre-built binaries and packages are published on [GitHub Releases](https://github.com/MohmdFo/Mofo-Language/releases) for macOS, Linux, and Windows, or you can build directly from source with Cargo.

## macOS & Linux (Install Script)

Install the latest release with automatic SHA-256 checksum verification:

```bash
curl -fsSL https://raw.githubusercontent.com/MohmdFo/Mofo-Language/main/scripts/install.sh | sh
```

To pin a specific version or custom target directory:

```bash
MOFO_VERSION=0.6.0 MOFO_INSTALL_DIR="$HOME/.local/bin" \
  curl -fsSL https://raw.githubusercontent.com/MohmdFo/Mofo-Language/main/scripts/install.sh | sh
```

## macOS & Linux (Homebrew)

```bash
brew tap MohmdFo/mofo https://github.com/MohmdFo/Mofo-Language
brew install MohmdFo/mofo/mofo
```

## Debian / Ubuntu (`.deb`)

Download `mofo_<version>_amd64.deb` from [Releases](https://github.com/MohmdFo/Mofo-Language/releases):

```bash
sudo dpkg -i mofo_0.6.0_amd64.deb
```

## Windows (Installer or `.zip`)

1. Download `mofo-<version>-windows-x86_64-setup.exe` (or `.zip`) from [Releases](https://github.com/MohmdFo/Mofo-Language/releases).
2. Run the setup wizard (or extract the `.zip` archive) and add the install folder (e.g. `C:\Program Files\MofoLanguage`) to `PATH`.
3. Verify in PowerShell:

```powershell
mofo --version
```

## From Source (Cargo)

Requires Rust (`rustc` + `cargo`, edition 2021):

```bash
git clone https://github.com/MohmdFo/Mofo-Language.git
cd Mofo-Language
cargo install --path .
mofo --version
```

Expected output:

```text
Mofo Language 0.6.0
```

## VS Code Extension (Syntax Highlighting & File Icons)

The VS Code extension in `editors/vscode/` provides TextMate syntax highlighting for `.mofo` files and the **Mofo File Icons** theme:

```bash
code --install-extension mofo-language-0.6.0.vsix
```

Select **Mofo File Icons** via **Preferences: File Icon Theme** in VS Code to show the Mofo logo beside `.mofo` files in the Explorer sidebar.
