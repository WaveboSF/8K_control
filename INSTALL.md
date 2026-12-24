# Installing 8K_control 0.3.7

*[Auf Deutsch](#deutsch)*

All setups install for your account only and need no administrator rights. To update, close the app and run the new setup. Theme, language and pairings are kept.

## Check the download

Download `SHA256SUMS` into the same folder and compare before you open anything:

- Linux: `sha256sum -c --ignore-missing SHA256SUMS`
- macOS: `shasum -a 256 -c --ignore-missing SHA256SUMS`
- Windows PowerShell: `Get-FileHash .\8K_control-0.3.7-Setup-x64.exe` and compare with the line in `SHA256SUMS`

The programs have no paid certificate, so Windows, macOS and Android ask before the first start. Keep the protection of your system switched on.

## Linux

You need an x86-64 desktop with OpenGL and glibc 2.31 or newer (for example Ubuntu 20.04, Debian 11, Fedora 32). Allow the **.run** file to be executed in its properties and open it, or in a terminal:

```sh
chmod +x 8K_control-0.3.7-Setup-amd64.run
./8K_control-0.3.7-Setup-amd64.run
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

Unpack the setup and open **8K_control Setup**. macOS refuses the first time: open **System Settings → Privacy & Security**, scroll down and choose **Open Anyway**. macOS can ask the same once more for the installed app. When it asks whether 8K_control may find devices in the local network, allow it, otherwise the app cannot reach your devices.

- **Remove:** open **8K_control Setup** again and choose **Remove …**.
- The app is in the folder **Applications** of your home folder. You can also use the app ZIP and move the app wherever you like.

## Android 10 and newer

For 64-bit devices (arm64), as nearly all are. Open the APK on the phone or tablet and allow the installation from this source. A newer version is installed over the old one and keeps the pairings. Remove it like every other app. Android then deletes the settings and the keys; the devices keep an old entry in their lists.

## iPhone

A feasibility study for people who like to tinker. It is still version 0.3.0 and controls only the Sync Box. The file [**8K_control-0.3.0-iPhone-unsigned.ipa**](https://github.com/WaveboSF/8K_control/releases/download/v0.3.0/8K_control-0.3.0-iPhone-unsigned.ipa) is not signed, and an iPhone only opens apps that are. You sign it with your own Apple account.

You need a Mac or a Windows PC, a cable, an Apple account (a free one is enough) and an iPhone with iOS 17.4 or newer. Only iOS 27 is tested, in the simulator.

1. Install a program that signs an IPA with your Apple account and puts it on the iPhone, for example [AltStore Classic](https://faq.altstore.io/altstore-classic) (not AltStore PAL, which cannot do this) or [Sideloadly](https://sideloadly.io). On Windows both also need iTunes from Apple; follow their own guides. They are made by others, and we have not checked them. They ask for your Apple account, so read how they handle it; a second account only for this purpose is a good idea.
2. Connect the iPhone and install the IPA with that program.
3. On the iPhone, switch on **Settings → Privacy & Security → Developer Mode**. The entry appears once such a program has connected to the iPhone or tried an installation. The iPhone restarts and asks you to confirm.
4. If the iPhone does not trust the app, confirm your own account in **Settings → General → VPN & Device Management**.
5. Open 8K_control and allow access to the local network. If you refused it: **Settings → Privacy & Security → Local Network**.

With a free account, at most three such apps fit on an iPhone, and each stops opening after 7 days until it is signed again. Both programs can do that by themselves while the computer is on and in the same network. With the paid Apple Developer Program a signature lasts up to one year. Signed again with the same account, the app normally keeps its pairing.

- **Remove:** like every other app. iOS then deletes the settings and the key; the box keeps an old entry in its list.

## Settings and pairing

The setups for Linux, Windows and macOS ask when you remove the app: keep the settings for later, or delete them. If you delete them, the app also signs off from the box. If the box is not reachable at that moment, an old entry stays in its list, but the key to it is deleted. A Bridge and a TV always keep such an entry.

| System | Folder |
| --- | --- |
| Linux | `~/.config/control_8k` |
| Windows | `%APPDATA%\control_8k` |
| macOS | `~/Library/Application Support/control_8k` |

## Deutsch

Alle Setups installieren nur für dein Benutzerkonto und brauchen keine Administratorrechte. Zum Aktualisieren die App schließen und das neue Setup öffnen. Thema, Sprache und Kopplungen bleiben erhalten.

Die Programme haben kein gekauftes Zertifikat, deshalb fragen Windows, macOS und Android vor dem ersten Start nach. Lass den Schutz deines Systems eingeschaltet. Die Prüfsummen stehen in `SHA256SUMS`, die Befehle zum Vergleichen [oben](#check-the-download).

- **Linux:** Nötig sind ein x86-64-Desktop mit OpenGL und glibc 2.31 oder neuer (zum Beispiel Ubuntu 20.04, Debian 11, Fedora 32). Die **.run**-Datei in ihren Eigenschaften ausführbar machen und öffnen. **Entfernen:** Rechtsklick auf 8K_control im Startmenü, **Installieren oder entfernen**.
- **Windows 10 und 11:** Das Setup öffnen. Bei „Der Computer wurde durch Windows geschützt“ auf **Weitere Informationen** und **Trotzdem ausführen** klicken. **Entfernen:** **Einstellungen → Apps → Installierte Apps → 8K_control** (Windows 10: **Apps & Features**).
- **macOS ab 27** (ältere Versionen sind nicht getestet): Das Setup entpacken und **8K_control Setup** öffnen. Beim ersten Mal lehnt macOS ab: **Systemeinstellungen → Datenschutz & Sicherheit** öffnen und unten **Dennoch öffnen** wählen. Für die installierte App kann macOS noch einmal fragen. Den Zugriff auf das lokale Netzwerk bitte erlauben, sonst erreicht die App deine Geräte nicht. **Entfernen:** **8K_control Setup** noch einmal öffnen und **Entfernen …** wählen.
- **Android ab 10,** 64 Bit (arm64) wie fast alle Geräte: Die APK auf dem Handy oder Tablet öffnen und die Installation aus dieser Quelle erlauben. Eine neuere Fassung wird über die alte installiert und behält die Kopplungen. **Entfernen** wie jede andere App.
- **iPhone** (Machbarkeitsstudie): siehe [unten](#iphone-auf-deutsch).

Beim Entfernen fragen die Setups für Linux, Windows und macOS, ob auch Einstellungen und Kopplung gelöscht werden sollen. Dann meldet sich die App auch an der Box ab. An einer Bridge und einem Fernseher bleibt ein alter Eintrag, der Schlüssel dazu ist gelöscht.

### iPhone auf Deutsch

Eine Machbarkeitsstudie für Bastler. Sie ist noch die Version 0.3.0 und steuert nur die Sync Box. Die Datei [**8K_control-0.3.0-iPhone-unsigned.ipa**](https://github.com/WaveboSF/8K_control/releases/download/v0.3.0/8K_control-0.3.0-iPhone-unsigned.ipa) ist nicht signiert, und ein iPhone öffnet nur signierte Apps. Du signierst sie mit deinem eigenen Apple-Konto.

Du brauchst einen Mac oder Windows-PC, ein Kabel, ein Apple-Konto (ein kostenloses genügt) und ein iPhone ab iOS 17.4. Getestet ist nur iOS 27, im Simulator.

1. Ein Programm installieren, das eine IPA mit deinem Apple-Konto signiert und auf das iPhone bringt, zum Beispiel [AltStore Classic](https://faq.altstore.io/altstore-classic) (nicht AltStore PAL, das kann das nicht) oder [Sideloadly](https://sideloadly.io). Unter Windows brauchen beide auch iTunes von Apple; bitte ihren eigenen Anleitungen folgen. Sie sind von anderen und von uns nicht geprüft. Sie fragen nach deinem Apple-Konto, lies also nach, wie sie damit umgehen; ein zweites Konto nur dafür ist eine gute Idee.
2. Das iPhone anschließen und die IPA mit diesem Programm installieren.
3. Auf dem iPhone **Einstellungen → Datenschutz & Sicherheit → Entwicklermodus** einschalten. Der Eintrag erscheint, sobald sich ein solches Programm mit dem iPhone verbunden oder eine Installation versucht hat. Das iPhone startet neu und fragt noch einmal nach.
4. Vertraut das iPhone der App nicht, unter **Einstellungen → Allgemein → VPN und Geräteverwaltung** das eigene Konto bestätigen.
5. 8K_control öffnen und den Zugriff auf das lokale Netzwerk erlauben. Wurde er abgelehnt: **Einstellungen → Datenschutz & Sicherheit → Lokales Netzwerk**.

Mit einem kostenlosen Konto passen höchstens drei solche Apps auf ein iPhone, und jede öffnet sich nach 7 Tagen nicht mehr, bis sie neu signiert ist. Beide Programme können das von selbst erledigen, solange der Computer läuft und im selben Netz ist. Mit dem bezahlten Entwicklerprogramm von Apple hält eine Signatur bis zu einem Jahr. Mit demselben Konto neu signiert, behält die App normalerweise ihre Kopplung.

**Entfernen** wie jede andere App. iOS löscht dabei Einstellungen und Schlüssel; in der Liste der Box bleibt ein alter Eintrag.
