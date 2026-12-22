# Installing 8K_control 0.3.0

*[Auf Deutsch](#deutsch)*

All setups install for your account only and need no administrator rights. To update, close the app and run the new setup. Theme, language and pairing are kept.

## Check the download

Download `SHA256SUMS` into the same folder and compare before you open anything:

- Linux: `sha256sum -c --ignore-missing SHA256SUMS`
- macOS: `shasum -a 256 -c --ignore-missing SHA256SUMS`
- Windows PowerShell: `Get-FileHash .\8K_control-0.3.0-Setup-x64.exe` and compare with the line in `SHA256SUMS`

The programs have no paid certificate, so Windows, macOS and Android ask before the first start. Keep the protection of your system switched on.

## Linux

You need an x86-64 desktop with OpenGL and glibc 2.31 or newer (for example Ubuntu 20.04, Debian 11, Fedora 32). Allow the **.run** file to be executed in its properties and open it, or in a terminal:

```sh
chmod +x 8K_control-0.3.0-Setup-amd64.run
./8K_control-0.3.0-Setup-amd64.run
```

- **Remove:** right-click 8K_control in the start menu and choose **Install or remove**, or open the setup again.
- **For scripts:** `--install [--desktop]` and `--remove [--forget]`.
- The app is one file, `~/.local/bin/control_8k`, with an icon and a menu entry below `~/.local/share`. The archive contains the same program and runs without installation. `control_8k --licenses` prints the licenses of the libraries.

## Windows 10 and 11

Open the setup. If Windows shows "Windows protected your PC", choose **More info** and **Run anyway**.

- **Remove:** **Settings → Apps → Installed apps → 8K_control** (Windows 10: **Apps & features**).
- **For scripts:** `/S`, with `/DESKTOP=1` for an icon on the desktop; `uninstall.exe /S`, with `/FORGET` to delete settings and pairing too.
- The app is in `%LOCALAPPDATA%\Programs\8K_control`. The ZIP contains the same program and runs without installation.

## macOS 27 and newer

Older versions are not tested.

Unpack the setup and open **8K_control Setup**. macOS refuses the first time: open **System Settings → Privacy & Security**, scroll down and choose **Open Anyway**. macOS can ask the same once more for the installed app. When it asks whether 8K_control may find devices in the local network, allow it, otherwise the app cannot reach the box.

- **Remove:** open **8K_control Setup** again and choose **Remove …**.
- The app is in the folder **Applications** of your home folder. You can also use the app ZIP and move the app wherever you like.

## Android 10 and newer

Open the APK on the phone and allow the installation from this source. Remove it like every other app. Android then deletes the settings and the key; the box keeps an old entry in its list.

## Settings and pairing

The setups for Linux, Windows and macOS ask when you remove the app: keep the settings for later, or delete them. If you delete them, the app also signs off from the box. If the box is not reachable at that moment, an old entry stays in its list, but the key to it is deleted.

| System | Folder |
| --- | --- |
| Linux | `~/.config/control_8k` |
| Windows | `%APPDATA%\control_8k` |
| macOS | `~/Library/Application Support/control_8k` |

## Deutsch

Alle Setups installieren nur für dein Benutzerkonto und brauchen keine Administratorrechte. Zum Aktualisieren die App schließen und das neue Setup öffnen. Thema, Sprache und Kopplung bleiben erhalten.

Die Programme haben kein gekauftes Zertifikat, deshalb fragen Windows, macOS und Android vor dem ersten Start nach. Die Prüfsummen stehen in `SHA256SUMS`, die Befehle zum Vergleichen [oben](#check-the-download).

- **Linux:** Die **.run**-Datei in ihren Eigenschaften ausführbar machen und öffnen. **Entfernen:** Rechtsklick auf 8K_control im Startmenü, **Installieren oder entfernen**.
- **Windows 10 und 11:** Das Setup öffnen. Bei „Der Computer wurde durch Windows geschützt“ auf **Weitere Informationen** und **Trotzdem ausführen** klicken. **Entfernen:** **Einstellungen → Apps → Installierte Apps → 8K_control** (Windows 10: **Apps & Features**).
- **macOS ab 27** (ältere Versionen sind nicht getestet): Das Setup entpacken und **8K_control Setup** öffnen. Beim ersten Mal lehnt macOS ab: **Systemeinstellungen → Datenschutz & Sicherheit** öffnen und unten **Dennoch öffnen** wählen. Für die installierte App kann macOS noch einmal fragen. Den Zugriff auf das lokale Netzwerk bitte erlauben, sonst erreicht die App die Box nicht. **Entfernen:** **8K_control Setup** noch einmal öffnen und **Entfernen …** wählen.
- **Android ab 10:** Die APK auf dem Handy öffnen und die Installation aus dieser Quelle erlauben. **Entfernen** wie jede andere App.

Beim Entfernen fragen die Setups für Linux, Windows und macOS, ob auch Einstellungen und Kopplung gelöscht werden sollen. Dann meldet sich die App auch an der Box ab.
