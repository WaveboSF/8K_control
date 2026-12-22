# <img src="assets/icon256.png" width="48" height="48" alt=""> 8K_control

App to control the Sync Box 8K of a well-known ambient light maker in your home network, without all the bells and whistles.

*App zur Ansteuerung der Sync Box 8K eines bekannten Ambient-Light-Herstellers im Heimnetz ohne Pipapo. [Auf Deutsch weiterlesen](#deutsch)*

**[Version 0.3.0](https://github.com/WaveboSF/8K_control/releases/tag/v0.3.0)** · [Installation](INSTALL.md) · [Changes](CHANGELOG.md)

![The window in three of the 16 themes: Amber, Sea and Gold Nebula](docs/window.png)

- **All you need in the evening:** sync on and off, mode, intensity, brightness and HDMI input in one window. The PC version also shows and installs updates of the box.
- **Direct:** the app talks to the box in your home network. No account, no cloud, no advertising, nothing is collected.
- **Calm:** 16 dark glass themes that do not distract from the film.
- For Linux, Windows, macOS and Android, and as a feasibility study for the iPhone. German and English; the app follows the language of the system, and the round "i" button changes it.

![The choice of the 16 themes](docs/themes.png)

![On the Android phone: Milky Way, Sapphire and Grassland](docs/phone.png)

![On the iPhone: Amethyst, Gold Nebula and Sea](docs/iphone.png)

## Download

| System | Setup | Without setup |
| --- | --- | --- |
| Linux x86-64 | [Installer](https://github.com/WaveboSF/8K_control/releases/download/v0.3.0/8K_control-0.3.0-Setup-amd64.run) | [TAR.GZ](https://github.com/WaveboSF/8K_control/releases/download/v0.3.0/8K_control-0.3.0-linux-x86_64.tar.gz) |
| Windows 10 and 11 x64 | [Installer](https://github.com/WaveboSF/8K_control/releases/download/v0.3.0/8K_control-0.3.0-Setup-x64.exe) | [ZIP](https://github.com/WaveboSF/8K_control/releases/download/v0.3.0/8K_control-0.3.0-Windows-x64.zip) |
| macOS 27 and newer | [Installer](https://github.com/WaveboSF/8K_control/releases/download/v0.3.0/8K_control-0.3.0-macOS-universal-Setup.zip) | [App ZIP](https://github.com/WaveboSF/8K_control/releases/download/v0.3.0/8K_control-0.3.0-macOS-universal.zip) |
| Android 10 and newer | [APK](https://github.com/WaveboSF/8K_control/releases/download/v0.3.0/8K_control-0.3.0-android.apk) | |
| iPhone, [feasibility study](#iphone-a-feasibility-study) | | [IPA, unsigned](https://github.com/WaveboSF/8K_control/releases/download/v0.3.0/8K_control-0.3.0-iPhone-unsigned.ipa) |

[SHA-256 checksums](https://github.com/WaveboSF/8K_control/releases/download/v0.3.0/SHA256SUMS) · [How to install and remove](INSTALL.md)

## iPhone: a feasibility study

The iPhone version shows that it can be done. It is a native app with the same functions, themes and languages as the Android version, but it is not in the App Store, and the file is **not signed**. An iPhone only accepts it after you have signed it with your own Apple account, for which you need a Mac or a Windows PC. With a free account it runs for 7 days at a time. So this is for people who like to tinker. [How it works](INSTALL.md#iphone)

It was tested in the simulator with iOS 27 and a made-up box, not yet on a real iPhone.

## First start

Press **Find and pair the Sync Box**. When the app asks for it, hold the button on the front of the box for about 3 seconds, until its LED blinks green. The box and the PC or phone must be in the same home network. On macOS and the iPhone, allow access to the local network when the system asks.

This is needed once for each device. The box gives the app a key, and the app keeps it only on your device. From then on it connects by itself. If the box gets another address in your network, for example from a new router, choose **Pair again**.

## Which box?

Only the 8K version is supported. A hint for tinkerers: as far as known, the 4K versions use the same interface, so an adaptation should be possible. Not planned here and not tested.

## Build from source on Linux

This repository contains the source of the Linux version. The versions for Windows, macOS, Android and the iPhone are available as downloads only. You need a recent stable Rust, a C compiler and a desktop with OpenGL.

```sh
./install-linux.sh        # builds the app and adds it to the start menu
cargo test                # needs no box
./tools/build-linux.sh    # setup and archive in release/
```

`control_8k --status` prints the state of the paired box in a terminal.

## Please note

This is a private project. It is not a product of the maker of the box, and it is neither connected with, checked nor supported by that maker. All names and trademarks belong to their owners. No warranty. Quickly changing light can cause discomfort or, in sensitive people, seizures: stop if you feel unwell.

## Contributors

[**S.F. WaveboSF**](https://github.com/WaveboSF) and [**Claude**](https://github.com/claude) from Anthropic wrote this program together. S.F. had the idea, sets the direction, tests on real devices and decides what ships. Claude writes the code, the tests and the documentation.

The toucan only wanted to dim the lights. 🦜

## License

Copyright © 2026 S.F. WaveboSF. Released under the [MIT License](LICENSE). Libraries and fonts keep their own licenses: see the [notices for Linux](assets/NOTICE.txt) or those in your download.

The toucan, the patterns and the landscapes are made for this app. Space photos: NASA, NASA/JPL-Caltech, University of Wisconsin; cropped, darkened and partly recoloured. They are not covered by the MIT License. NASA does not endorse this app.

![Info with version, copyright and license](docs/info.png)

## Deutsch

App zur Ansteuerung der Sync Box 8K im Heimnetz ohne Pipapo: Sync ein und aus, Modus, Intensität, Helligkeit und HDMI-Eingang in einem Fenster. Die PC-Fassung zeigt und installiert auch Updates der Box. Kein Konto, keine Cloud, keine Werbung, es wird nichts gesammelt. 16 ruhige, dunkle Glasthemen für den Abend, auf Deutsch und Englisch.

**Herunterladen:** Die Tabelle [oben](#download) enthält die Fassungen für Linux, Windows, macOS, Android und das iPhone. Wie man installiert und wieder entfernt, steht in der [Anleitung](INSTALL.md#deutsch).

**iPhone:** Die iPhone-Fassung ist eine Machbarkeitsstudie. Sie kann dasselbe wie die Android-Fassung, steht aber nicht im App Store, und die Datei ist **nicht signiert**. Ein iPhone nimmt sie erst an, wenn du sie an einem Mac oder Windows-PC mit deinem eigenen Apple-Konto signiert hast. Mit einem kostenlosen Konto läuft sie jeweils 7 Tage. Das ist also etwas für Bastler. Getestet ist sie im Simulator mit iOS 27 und einer erfundenen Box, noch nicht auf einem echten iPhone. [So geht es](INSTALL.md#iphone-auf-deutsch)

**Erster Start:** „Sync Box suchen und koppeln“ drücken. Wenn die App dazu auffordert, den Knopf vorn an der Box etwa 3 Sekunden halten, bis die LED grün blinkt. Box und PC oder Handy müssen im selben Heimnetz sein. Auf macOS und dem iPhone den Zugriff auf das lokale Netzwerk erlauben, wenn das System danach fragt. Das ist auf jedem Gerät nur einmal nötig: Die App merkt sich den Schlüssel der Box, nur auf deinem Gerät, und verbindet sich danach von selbst. Bekommt die Box im Heimnetz eine andere Adresse, zum Beispiel durch einen neuen Router, einfach **Neu koppeln** wählen.

**Welche Box?** Unterstützt wird nur die 8K-Version. Ein Hinweis für Bastler: Soweit bekannt, haben die 4K-Versionen dieselbe Schnittstelle, eine Anpassung sollte also möglich sein. Hier ist das nicht geplant und nicht getestet.

**Quellcode:** Hier liegt der Quellcode der Linux-Fassung unter der MIT-Lizenz. Die anderen Fassungen gibt es nur als fertige Programme. [**S.F. WaveboSF**](https://github.com/WaveboSF) und [**Claude**](https://github.com/claude) von Anthropic haben das Programm gemeinsam geschrieben.

**Hinweis:** Dies ist ein privates Projekt. Es ist kein Produkt des Herstellers der Box, steht in keiner Verbindung zu ihm und wurde von ihm weder geprüft noch unterstützt. Alle Namen und Marken gehören ihren Inhabern. Ohne Gewähr. Schnell wechselndes Licht kann Unwohlsein oder bei empfindlichen Menschen Anfälle auslösen: bei Beschwerden bitte beenden.
