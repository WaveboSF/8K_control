# <img src="assets/icon256.png" width="48" height="48" alt=""> 8K_control

App to control the Sync Box 8K of a well-known ambient light maker in your home network, without all the bells and whistles.

*App zur Ansteuerung der Sync Box 8K eines bekannten Ambient-Light-Herstellers im Heimnetz ohne Pipapo. [Auf Deutsch weiterlesen](#deutsch)*

**[Version 0.3.7](https://github.com/WaveboSF/8K_control/releases/tag/v0.3.7)** · [Installation](INSTALL.md) · [Changes](CHANGELOG.md)

![The three pages Lights, Sync Box and Devices in the themes Amber, Sea and Gold Nebula](docs/window.png)

- **All you need in the evening:** the lights, the Sync Box and the home cinema in one app, one key apart.
- **Lights:** a press on a room switches it off, or on again as it was, every lamp with its own brightness and colour. Scenes, colours, white tones and single lamps are one step further. One key switches all lamps off when you go to bed, and the same key brings them back.
- **Film:** when a film starts, the other lamps are dimmed and WiZ lamps go off. When it ends, every lamp is as before. One key turns TV, amplifier and player on one after the other, with pauses you choose.
- **Sync Box:** sync on and off, mode, intensity, brightness and HDMI input. The app also shows and installs updates of the box.
- **Works without a Sync Box too:** for the lamps alone, or together with TV, amplifier and player.
- **Direct:** the app talks to your devices in your home network. No account, no cloud, no advertising, nothing is collected.
- **Calm:** 16 dark glass themes that do not distract from the film. If you like, the theme follows the colour of the lamps.
- For Linux, Windows, macOS and Android, and as a feasibility study for the iPhone. German and English; the app follows the language of the system, and the options change it.

![On the Android phone: the lights in Milky Way, an open room in Sapphire, everything off in Grassland](docs/phone.png)

![The choice of the 16 themes](docs/themes.png)

All rooms, lamps and devices in the pictures are made up.

## Download

| System | Setup | Without setup |
| --- | --- | --- |
| Linux x86-64 | [Installer](https://github.com/WaveboSF/8K_control/releases/download/v0.3.7/8K_control-0.3.7-Setup-amd64.run) | [TAR.GZ](https://github.com/WaveboSF/8K_control/releases/download/v0.3.7/8K_control-0.3.7-linux-x86_64.tar.gz) |
| Windows 10 and 11 x64 | [Installer](https://github.com/WaveboSF/8K_control/releases/download/v0.3.7/8K_control-0.3.7-Setup-x64.exe) | [ZIP](https://github.com/WaveboSF/8K_control/releases/download/v0.3.7/8K_control-0.3.7-Windows-x64.zip) |
| macOS 27 and newer | [Installer](https://github.com/WaveboSF/8K_control/releases/download/v0.3.7/8K_control-0.3.7-macOS-universal-Setup.zip) | [App ZIP](https://github.com/WaveboSF/8K_control/releases/download/v0.3.7/8K_control-0.3.7-macOS-universal.zip) |
| Android 10 and newer, 64-bit (arm64) | [APK](https://github.com/WaveboSF/8K_control/releases/download/v0.3.7/8K_control-0.3.7-android.apk) | |
| iPhone, [feasibility study](#iphone-a-feasibility-study), still 0.3.0 | | [IPA, unsigned](https://github.com/WaveboSF/8K_control/releases/download/v0.3.0/8K_control-0.3.0-iPhone-unsigned.ipa) |

[SHA-256 checksums](https://github.com/WaveboSF/8K_control/releases/download/v0.3.7/SHA256SUMS) ([iPhone](https://github.com/WaveboSF/8K_control/releases/download/v0.3.0/SHA256SUMS)) · [How to install and remove](INSTALL.md)

## Which devices?

| Device | What you need |
| --- | --- |
| Sync Box | only the 8K version |
| Bridge of the same maker | the square one with the round button, any number of them |
| WiZ lamps | nothing. If a lamp refuses, allow local control in the WiZ app: Settings, Security |
| TV | Google TV or Android TV |
| Amplifier | Lyngdorf, Denon or Marantz, connected to the network |
| Player | Dune, or one with Google TV or Android TV |

TV, amplifier and player can only be turned on by the app when their own network or standby settings allow it. If an amplifier or a Dune player does not answer, the app says where to find that setting; for Google TV and Android TV, look in the settings of the device.

A hint for tinkerers: as far as known, the 4K versions of the Sync Box use the same interface, so an adaptation should be possible. Not planned here and not tested.

## iPhone: a feasibility study

The iPhone version shows that it can be done. It is still version 0.3.0: a native app that controls the Sync Box, without the lights and the home cinema. It is not in the App Store, and the file is **not signed**. An iPhone only accepts it after you have signed it with your own Apple account, for which you need a Mac or a Windows PC. With a free account it runs for 7 days at a time. So this is for people who like to tinker. [How it works](INSTALL.md#iphone)

It was tested in the simulator with iOS 27 and a made-up box, not yet on a real iPhone.

![On the iPhone, version 0.3.0: Amethyst, Gold Nebula and Sea](docs/iphone.png)

## First start

1. Turn your devices on, open the page **Devices** and press **Look for devices**. This takes about ten seconds. The app then asks the addresses of your home network for devices it knows. WiZ lamps need nothing more.
2. Press **Pair all** and do what the app says: hold the button on the front of the Sync Box for about 3 seconds, until its LED blinks green, press the round button on the Bridge, type the code that the TV shows. If a device is missing, enter its address.

The devices and the PC or phone must be in the same home network, not in the Wi-Fi for guests. On macOS and the iPhone, allow access to the local network when the system asks.

This is needed once for each PC or phone. The app keeps the keys of the devices only there. From then on it connects by itself. If the router has given a device another address, the app finds Sync Box, Bridge and Google TV or Android TV again by itself; for WiZ lamps, amplifiers and other players press **Look for devices** once more.

What happens to the lamps after a film is done by the app, so leave it open during the film. If it was closed, "On again as before" can still bring back what was lit.

## Build from source on Linux

This repository contains the source of the Linux version. The versions for Windows, macOS, Android and the iPhone are available as downloads only. You need a recent stable Rust, a C compiler and a desktop with OpenGL.

```sh
./install-linux.sh        # builds the app and adds it to the start menu
./tools/test_units.sh     # tests, need no device; after the first build, needs python3
./tools/test_cinema.sh    # the whole cinema with made-up devices; needs uv, python3 and openssl
./tools/build-linux.sh    # setup and archive in release/
```

Both test scripts cut themselves off from the network with `unshare`, which some systems do not allow normal users.

`control_8k --status` prints the state of the paired box in a terminal.

## Please note

This is a private project. It is not a product of the makers of these devices, and it is neither connected with, checked nor supported by them. Names of devices only say what the app works with. All names and trademarks belong to their owners. No warranty. Quickly changing light can cause discomfort or, in sensitive people, seizures: stop if you feel unwell.

## Contributors

[**S.F. WaveboSF**](https://github.com/WaveboSF) and [**Claude**](https://github.com/claude) from Anthropic wrote this program together. S.F. had the idea, sets the direction, tests on real devices and decides what ships. Claude writes the code, the tests and the documentation.

The toucan only wanted to dim the lights. 🦜

## License

Copyright © 2026 S.F. WaveboSF. Released under the [MIT License](LICENSE). Libraries and fonts keep their own licenses: see the [notices for Linux](assets/NOTICE.txt) or those in your download.

The toucan, the patterns and the landscapes are made for this app. Space photos: NASA, NASA/JPL-Caltech, University of Wisconsin; cropped, darkened and partly recoloured. They are not covered by the MIT License. NASA does not endorse this app.

![Info with version, copyright and license](docs/info.png)

## Deutsch

App zur Ansteuerung der Sync Box 8K im Heimnetz ohne Pipapo, seit 0.3.7 auch für die Lampen und das Heimkino. Kein Konto, keine Cloud, keine Werbung, es wird nichts gesammelt. 16 ruhige, dunkle Glasthemen für den Abend, auf Deutsch und Englisch.

- **Licht:** Ein Druck auf einen Raum schaltet ihn aus oder wieder an wie vorher, jede Lampe mit ihrer eigenen Helligkeit und Farbe. Szenen, Farben, Weißtöne und einzelne Lampen sind einen Schritt weiter. Eine Taste schaltet vor dem Schlafen alle Lampen aus, und dieselbe holt sie zurück.
- **Film:** Beginnt ein Film, werden die anderen Lampen gedimmt, und WiZ-Lampen gehen aus. Ist er zu Ende, ist jede Lampe wieder wie vorher. Eine Taste schaltet Fernseher, Verstärker und Player nacheinander ein, mit Pausen, die du festlegst.
- **Sync Box:** Sync ein und aus, Modus, Intensität, Helligkeit und HDMI-Eingang. Die App zeigt und installiert auch Updates der Box.
- **Auch ohne Sync Box:** nur für die Lampen oder auch mit Fernseher, Verstärker und Player.

**Herunterladen:** Die Tabelle [oben](#download) enthält die Fassungen für Linux, Windows, macOS, Android und das iPhone. Wie man installiert und wieder entfernt, steht in der [Anleitung](INSTALL.md#deutsch).

**iPhone:** Die iPhone-Fassung ist eine Machbarkeitsstudie. Sie ist noch die Version 0.3.0 und steuert nur die Sync Box, ohne Licht und Heimkino. Sie steht nicht im App Store, und die Datei ist **nicht signiert**. Ein iPhone nimmt sie erst an, wenn du sie an einem Mac oder Windows-PC mit deinem eigenen Apple-Konto signiert hast. Mit einem kostenlosen Konto läuft sie jeweils 7 Tage. Das ist also etwas für Bastler. Getestet ist sie im Simulator mit iOS 27 und einer erfundenen Box, noch nicht auf einem echten iPhone. [So geht es](INSTALL.md#iphone-auf-deutsch)

**Erster Start:** Die Geräte einschalten, die Seite **Geräte** öffnen und **Geräte suchen** drücken. Das dauert etwa zehn Sekunden. Die App fragt dabei die Adressen in deinem Heimnetz nach Geräten, die sie kennt. WiZ-Lampen sind damit schon fertig. Dann **Alle koppeln** drücken und tun, was die App sagt: den Knopf vorn an der Sync Box etwa 3 Sekunden halten, bis die LED grün blinkt, den runden Knopf auf der Bridge drücken, den Code vom Fernseher eintippen. Fehlt ein Gerät, seine Adresse eingeben. Geräte und PC oder Handy müssen im selben Heimnetz sein, nicht im Gast-WLAN. Auf macOS und dem iPhone den Zugriff auf das lokale Netzwerk erlauben, wenn das System danach fragt. Das ist auf jedem PC oder Handy nur einmal nötig: Die App merkt sich die Schlüssel, nur dort, und verbindet sich danach von selbst. Hat der Router einem Gerät eine andere Adresse gegeben, findet sie Sync Box, Bridge und Google TV oder Android TV von selbst wieder; bei WiZ-Lampen, Verstärkern und anderen Playern noch einmal **Geräte suchen** drücken.

**Nach dem Film** stellt die App die Lampen wieder her, sie muss also während des Films offen bleiben. War sie zu, holt „Wieder an wie vorher“ oft noch zurück, was an war.

**Welche Geräte?** Von der Sync Box nur die 8K-Version, dazu die Bridge desselben Herstellers (auch mehrere), WiZ-Lampen, Fernseher mit Google TV oder Android TV, Verstärker von Lyngdorf, Denon und Marantz, Player von Dune oder mit Google TV oder Android TV. Lehnt eine WiZ-Lampe ab, in der WiZ-App unter Einstellungen, Sicherheit die lokale Steuerung erlauben. Fernseher, Verstärker und Player kann die App nur einschalten, wenn deren eigene Netzwerk- oder Standby-Einstellungen das zulassen. Antwortet ein Verstärker oder ein Player von Dune nicht, sagt die App, wo das steht; bei Google TV und Android TV bitte in den Einstellungen des Geräts nachsehen. Ein Hinweis für Bastler: Soweit bekannt, haben die 4K-Versionen der Sync Box dieselbe Schnittstelle, eine Anpassung sollte also möglich sein. Hier ist das nicht geplant und nicht getestet.

**Quellcode:** Hier liegt der Quellcode der Linux-Fassung unter der MIT-Lizenz. Die anderen Fassungen gibt es nur als fertige Programme. [**S.F. WaveboSF**](https://github.com/WaveboSF) und [**Claude**](https://github.com/claude) von Anthropic haben das Programm gemeinsam geschrieben.

**Hinweis:** Dies ist ein privates Projekt. Es ist kein Produkt der Hersteller dieser Geräte, steht in keiner Verbindung zu ihnen und wurde von ihnen weder geprüft noch unterstützt. Gerätenamen sagen nur, womit die App zusammenarbeitet. Alle Namen und Marken gehören ihren Inhabern. Ohne Gewähr. Schnell wechselndes Licht kann Unwohlsein oder bei empfindlichen Menschen Anfälle auslösen: bei Beschwerden bitte beenden.
