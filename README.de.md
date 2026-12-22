[English](README.md) · **Deutsch**

<img src="data/icons/hicolor/256x256/apps/io.github.balko16.yotun-files.png" width="96" align="right" alt="">

# Yotun Files

Dateimanager für Linux: bis zu drei Spalten, Farben aus dem System-Theme oder im eigenen Design.
Rust + GTK 4 (ohne libadwaita, damit System-Themes greifen). Läuft unter Wayland und X11.

![Yotun Files mit drei Spalten: ein Ordner als Liste, eine Sammlung mit Fotos und einem PDF aus verschiedenen Ordnern, dieselben Fotos als Symbole](docs/screenshots/main-window.png)

## Installieren

Eine Zeile im Terminal – installiert die neueste Version für deinen Benutzer (ohne root) und prüft den
Download gegen die Prüfsummen der Version ([Skript vorher ansehen](install.sh), wenn du magst).

**Empfohlen** – die AppImage, für aktuelle Distributionen (glibc 2.39 oder neuer, z. B. Ubuntu 24.04+,
Fedora 40+, Debian 13); sie nutzt Theme, Symbole und Schriften deines Systems direkt:

```bash
curl -fsSL https://raw.githubusercontent.com/balko16/yotun-files/main/install.sh | sh
```

**Für ältere Distributionen oder wenn du Flatpak bevorzugst** – bringt die eigenen Bibliotheken mit (die
GNOME-Laufzeit von Flathub, beim ersten Mal ein größerer Download; `flatpak` muss installiert sein,
Flathub wird für deinen Benutzer als Quelle eingetragen, falls es fehlt):

```bash
curl -fsSL https://raw.githubusercontent.com/balko16/yotun-files/main/install.sh | sh -s -- --flatpak
```

Aktualisieren: dieselbe Zeile noch einmal ausführen. Wieder entfernen: `… | sh -s -- --uninstall` – deine
Einstellungen bleiben; war Yotun Files dein Standard-Dateimanager, übernimmt wieder der vorherige.
Hilfe: `… | sh -s -- --help`.

**Wayland:** Die AppImage läuft unter Wayland über XWayland (X11). Bei krummer Skalierung (z. B. 125 %)
kann die Schrift leicht unscharf wirken. Natives Wayland ist noch nicht getestet, lässt sich aber
ausprobieren: `GDK_BACKEND=wayland yotun-files`. Das Flatpak läuft direkt unter Wayland.

## Herunterladen

Oder die Pakete selbst von der [Release-Seite](https://github.com/balko16/yotun-files/releases) holen:

- **AppImage** – eine Datei, läuft auf den meisten Distributionen (glibc 2.39 oder neuer, z. B. Ubuntu 24.04+):
  ```bash
  chmod +x yotun-files-1.1.0-x86_64.AppImage
  ./yotun-files-1.1.0-x86_64.AppImage
  ```
- **Flatpak** – wird für deinen Benutzer installiert; die GNOME-Grundlage kommt von Flathub:
  ```bash
  flatpak install --user yotun-files-1.1.0.flatpak
  flatpak run io.github.balko16.yotun-files
  ```
  Das Flatpak darf auf alle deine Dateien zugreifen (es ist ein Dateimanager) und startet Systemprogramme
  wie `git`, `pdftoppm` oder `unzip` auf dem System, damit Vorschau und Git-Markierungen funktionieren.
  Es ist dadurch **nicht abgeschottet**: Es hat dieselben Rechte wie die AppImage.

Gebaut werden die Pakete mit `packaging/appimage.sh` und `packaging/flatpak.sh`.

## Bauen und starten

Voraussetzung (Ubuntu/Zorin 24.04): `sudo apt install rustc-1.91 cargo-1.91 libgtk-4-dev`

```bash
RUSTC=rustc-1.91 cargo-1.91 run --release
```

Tests des Kerns (Sortierung, Kopieren, Einstellungen):

```bash
RUSTC=rustc-1.91 cargo-1.91 test
```

Testlauf neben dem offenen Yotun Files (eigener Einstellungsordner):

```bash
YOTUN_FILES_KONFIG=/tmp/yotun-files-test ./target/release/yotun-files
```

Aufbau des Quellcodes:

- `src/kern/` – Logik ohne Oberfläche (Ordner lesen, natürliche Sortierung, Kopieren/Verschieben, Einstellungen)
- `src/platform/` – alles Systemabhängige; `linux.rs` und `windows.rs` (vorbereitet, nicht gebaut)
- `src/ui/` – GTK-Oberfläche, `basis.css` (immer) und `mac.css` (abschaltbar)

## Bedienung

| Taste | Wirkung |
|---|---|
| Tab | nächste Spalte |
| Enter / Doppelklick, F3 | Ordner öffnen bzw. Datei mit Standardprogramm |
| Rücktaste, Alt+↑ | übergeordneter Ordner (der verlassene Ordner bleibt markiert) |
| Alt+← | zurück |
| einfach tippen | springt zur passenden Datei (Menü: „Tippen filtert die Liste“ stellt um) |
| Strg+F | filtern; Esc leert den Filter |
| Alt+Umschalt+Enter | Ordnergrößen berechnen (auch Knopf und Rechtsklick), danach nach Größe sortierbar |
| Leertaste | Schnellansicht (Bild, PDF, Video/Audio, Text, Archiv-Inhalt, Ordner); Pfeiltasten blättern weiter, Leertaste/Esc schließt |
| Strg+I | Vorschauspalte mit Angaben zur Datei (je Spalte; Trennlinie verschiebbar) |
| F5 / F6 | in die andere Spalte kopieren / verschieben; bei gleichem Namen fragt der Konflikt-Dialog |
| F2 | umbenennen |
| F7 | neuer Ordner |
| F8, Entf | in den Papierkorb |
| Strg+M | Mehrfachaktionen: mehrere markierte Einträge umbenennen oder in Ordner sortieren (siehe unten) |
| Strg+1 / Strg+2 / Strg+3 | Liste / Symbole / Baum (je Spalte getrennt); im Baum klappt Pfeil rechts/links Ordner auf und zu, links auf einem Unterpunkt springt zum Elternordner |
| Strg+T / Strg+W | neuer Reiter (gleicher Ordner, gleiche Ansicht) / Reiter schließen; auch „+“ in der Pfadzeile, Mittelklick auf den Reiter |
| Strg+Tab, Strg+Bild↓ / Strg+Umschalt+Tab, Strg+Bild↑ | nächster / vorheriger Reiter der bedienten Spalte |
| Strg+Enter | markierten Ordner in einem neuen Reiter öffnen |
| Strg+# | ein- / zweispaltig (auch Spaltenwahl ▯ │ ▯▯ │ ▯▯▯ über den Listen); einspaltig bleiben die Reiter. Was eine zweite Spalte braucht (F5/F6-Knöpfe, Seiten tauschen), ist dann ausgeblendet; die Tasten F5/F6 fragen nach dem Ziel |
| Strg+H | versteckte Dateien (je Spalte getrennt) |
| Strg+D | aktuellen Ordner zu den Favoriten (Rechtsklick in der Seitenleiste entfernt) |
| Strg+U | Spalten tauschen (auch der Knopf „Seiten tauschen“ in der Mittelleiste) |
| Strg+K | mit Server verbinden (smb://, sftp://, ftp://, dav://) |
| Strg+L | Pfad eingeben |

## Als Standard-Dateimanager

Yotun Files nimmt Ordner und Dateien als Argumente (`yotun-files ~/Downloads`; bei Dateien wird
deren Ordner geöffnet und die Datei markiert) und bietet die Systemschnittstelle für „Im Ordner
anzeigen“ (D-Bus `org.freedesktop.FileManager1`).

Umschalten: Einstellungen → Standard-Dateimanager → **Yotun Files als Standard**. Der bisherige
Dateimanager wird dabei gesichert; **Zurück zum vorherigen** stellt ihn wieder her, ebenso
`install.sh --uninstall`.

- **AppImage und Quellcode:** Yotun Files übernimmt beides – Ordner und „Im Ordner anzeigen“ aus
  anderen Programmen (etwa dem Browser nach einem Download). Ein Anmeldeeintrag startet es ohne
  Fenster, damit es „Im Ordner anzeigen“ hält, bevor ein anderer Dateimanager es kann: Ein offenes
  Dolphin etwa behält diese Rolle, bis es geschlossen wird. Ein Dateimanager, der beim Umschalten
  offen ist, behält sie bis zum Schließen; ab der nächsten Anmeldung hat Yotun Files sie zuerst.
- **Flatpak:** Ordner öffnen sich in Yotun Files; „Im Ordner anzeigen“ bleibt beim Dateimanager des
  Systems (aus der Abschottung heraus lässt es sich nicht übernehmen).
- Aus dem Quellcode geht dasselbe im Terminal:

```bash
./packaging/als-standard.sh
./packaging/als-standard.sh --undo
```

## Kopieren: Warteschlange, Pause, Protokoll

Aufträge laufen nacheinander (weitere warten, „+2 wartend“); Pause und Abbrechen neben dem
Fortschritt, dazu Tempo und Restzeit. Ein Fehler bricht nie den ganzen Auftrag ab: die Datei wird
übersprungen und landet im **Fehlerprotokoll** (Knopf unten, Datei unter `~/.cache/yotun-files/protokolle`).
Wahlweise **Kopien prüfen** (Menü oder Einstellungen → Bedienung): jede Datei wird am Ziel nachgelesen und verglichen.
Ziehen und Ablegen: gleiches Laufwerk verschiebt, anderes kopiert; Strg kopiert, Umschalt verschiebt.

**Fortschritt in der Titelleiste:** Neben dem Titel steht ein Balken mit „bereits von gesamt · noch übrig · etwa Restzeit“; der Fenstertitel beginnt mit der Prozentzahl (sichtbar in der Taskleiste, auch wenn das Fenster im Hintergrund liegt). Unten stehen zusätzlich Tempo, aktuelle Datei, Pause und Abbrechen.

## Mehrfachaktionen

<img src="docs/screenshots/multiple-actions.png" width="480" align="right" alt="Mehrfachaktionen: Fotos nach einem Muster aus Name, Aufnahmedatum und Zähler umbenennen, mit Vorschau jedes neuen Namens">

Mindestens zwei Einträge markieren, dann Strg+M oder Rechtsklick → „Mehrfachaktionen …“. Das Fenster
zeigt vor dem Ausführen jede Änderung als Vorschau („alt → neu“); Probleme wie ein schon belegter
Name sind rot markiert. Strg+Z nimmt danach alles in einem Schritt zurück.

- **Umbenennen** nach Muster: `[Name]` (alter Name), `[Counter]` (laufende Nummer mit Startwert,
  Schrittweite und Stellen), `[Date]` (Änderungsdatum), `[Taken]` (Aufnahmedatum von Fotos), `[Folder]`
  (Name des Ordners), `[Ext]` (Endung). Dazu Suchen und Ersetzen (wahlweise ohne Rücksicht auf
  Groß-/Kleinschreibung), Groß-/Kleinschreibung ändern und Leerzeichen → Unterstriche.
- **In Ordner sortieren:** nach Datum in Jahr/Monat-Ordner (bei Fotos nach Aufnahmedatum), nach Art
  (Bilder, Dokumente, Audio, Videos, Archive, Sonstiges) oder alles in einen neuen Ordner. Ist ein Name
  im Ziel schon belegt, bekommt der neue „(2)“.

## Einstellungen

Zahnrad unten links in der Seitenleiste (oder Strg+,). Jede Änderung wirkt sofort und wird gespeichert.

Die Seiten sind danach geordnet, worauf eine Einstellung wirkt:

- **Darstellung:** Farbschema, Akzentfarbe, hell/dunkel; Lage und Form der Fensterknöpfe; Schrift wächst mit dem Fenster; eigene Stildatei, eigener Stil anwendbar
- **Fensteraufbau:** Arbeitsbereiche, Reiter; Leiste zwischen den Spalten mit Überschriften; Funktionstasten (Lage, Stil); Seitenleiste: Favoriten, Sammlungen und Server ein- oder ausschalten – Orte, Laufwerke und Zuletzt besucht stehen immer da, Anzahl der zuletzt besuchten Ordner
- **Dateiliste:** Zeilen (eng/normal/luftig), Symbolgröße für alle Reiter, Datei-Symbole; Git-Zeichen, Vorschaubilder, Vorschaubilder auf Netzlaufwerken
- **Bedienung:** Einfachklick öffnet, Tippen springt oder filtert, Rückfrage vor dem Papierkorb; Kopieren und Verschieben: Prüfsumme, Ersetztes in den Papierkorb
- **Rechtsklick-Menü:** jeden Eintrag ein-/ausblenden und umsortieren, „Standard wiederherstellen“
- **Sprache & Region:** Sprache und Formate (siehe unten)
- **Tastenkürzel:** Übersicht
- **Standard-Dateimanager:** umschalten und zurück (Hinweis: manche Theme- oder Einrichtungswerkzeuge setzen bei jedem Lauf ihren eigenen Standard-Dateimanager)
- **Über Yotun Files:** Version, Lizenz, Quellcode, Verbesserung vorschlagen, Problem melden

## Sprache und Region

- **Quellsprache ist Englisch:** Alle Texte im Quellcode und in der Oberfläche sind zuerst englisch.
- **Sprache der Oberfläche:** folgt dem System oder wird unter Einstellungen → Sprache & Region gewählt; die Änderung wirkt sofort – das Fenster wird in der neuen Sprache mit denselben Ordnern, Reitern und Spalten neu aufgebaut.
- **Deutsch** liegt in `po/de.po` (gettext-Format). Weitere Übersetzungen und Verbesserungen sind willkommen.
- **Sprache hinzufügen – ohne neu zu bauen:**
  1. Die Vorlage `po/yotun-files.pot` nehmen (alle englischen Texte mit leeren Übersetzungen).
  2. Jedes `msgstr` übersetzen – von Hand oder mit einem KI-Modell, z. B. *„Translate every msgstr of this gettext file into French. Keep the msgid lines unchanged, keep all {placeholders}, return the complete file.“*
  3. Im Kopf `Language` und `Language-Name` setzen und als `<code>.po` speichern (`fr.po`, `pt_BR.po` …).
  4. In `~/.local/share/yotun-files/languages/` legen (Knopf *Sprachordner öffnen* unter Einstellungen → Sprache & Region) und Yotun Files neu starten. Die Sprache steht dann in der Liste.
  Einträge, deren `{Platzhalter}` vom englischen Text abweichen, werden übergangen und zeigen Englisch – eine halb fertige Datei funktioniert also trotzdem. Sprachdateien in `/usr/share/yotun-files/languages/` gelten für alle Benutzer. Die Vorlage hält ein Test aktuell (`UPDATE_TEMPLATE=1 cargo test vorlage_aktuell`).
- **Formate** auf derselben Seite: Dezimal- und Tausendertrennzeichen, Datumsformat, Uhrzeitformat und Größeneinheiten (Schritte von 1000 oder 1024). Standardmäßig folgt jede Einstellung der Ländereinstellung des Systems.

## Alltag

- **Öffnen mit …** (Rechtsklick: passende Programme, „anderes Programm …“), **Terminal hier** (Umschalt+F4)
- **Rückgängig** (Strg+Z): Kopieren, Verschieben, Umbenennen, Anlegen, Papierkorb, Entpacken/Packen.
  Kopien und Neues gehen dabei in den Papierkorb, nie endgültig weg.
- **Papierkorb** (Seitenleiste → Orte): ansehen mit früherem Ort und Löschdatum, wiederherstellen,
  endgültig löschen und leeren nur mit Rückfrage
- **Laufwerke auswerfen** (Knopf in der Seitenleiste)
- **Pfadleiste** aus Knöpfen; Klick in die freie Fläche oder Strg+L zum Eintippen
- **Archive:** hier entpacken, als ZIP packen, als Ordner öffnen (ZIP, TAR, 7z, RAR)
- **Vorschaubilder** auch für Videos
- **Rechte ändern** im Informationsfenster (nur als Besitzer)
- **Verknüpfung anlegen** (Strg+Umschalt+F5), **Auswahl nach Muster** (Num+), **umkehren** (Num*)
- **Zoomen** der Symbolgröße: Strg+Mausrad, Strg+Plus/Minus/0 (je Spalte)
- **Ordnerbaum:** Umschalter Liste/Baum unten in der Seitenleiste (neben Einstellungen) oder F9; folgt dem Ordner der bedienten Spalte
- **Git-Zeichen** in Git-Projekten: ● geändert, + neu, ✓ vorgemerkt, ! Konflikt, ignorierte Dateien blass;
  Zweig und Zahlen in der Statuszeile (nur Anzeige, ändert nichts)

## Rechtsklick-Menü

Rechtsklick auf Datei, Ordner oder leere Fläche (auch Menü-Taste oder Umschalt+F10). Das Menü zeigt
nur, was zur Auswahl passt:

- **Pfad** oben (bei mehreren: Anzahl und Ordner), dazu „Pfad kopieren“
- **Symbolleiste** darunter: Kopieren, Ausschneiden (zum Verschieben), Einfügen, Favorit (Stern; gefüllt = schon Favorit, Klick nimmt heraus), Papierkorb (rot). Erklärung jeweils als Tooltip; jedes Symbol lässt sich in den Einstellungen ausblenden.
- Öffnen, bei Ordnern „In neuem Reiter öffnen“
- **Ausschneiden / Kopieren / Einfügen** (Strg+X/C/V) – über die Zwischenablage des Systems, im Format
  anderer Dateimanager (Nautilus, Nemo …): Kopieren hier, Einfügen dort und umgekehrt. „Einfügen“ erscheint nur,
  wenn Dateien in der Zwischenablage sind.
- **Zur Sammlung hinzufügen ›:** zeigt deine Sammlungen und nimmt genau die Auswahl auf – Dateien und
  Ordner (ohne Auswahl: den aktuellen Ordner); Sammlungen, die sie schon enthalten, sind mit
  „✓ enthalten“ markiert – ein Klick darauf nimmt sie wieder heraus; „Neue Sammlung …“ legt eine an
- Umbenennen, **Drucken …** (Strg+P; Druckdialog des Systems; nur bei Bildern, PDF und Text),
  **Informationen** (Alt+Enter; Fenster mit Vorschau, allen Angaben, bei Ordnern Gesamtgröße)
- In den Papierkorb

Das Menü hat einen eigenen, etwas dunkleren Ton (im dunklen Theme heller) mit Kante und Schatten und hebt sich so vom Fenster ab.

## Gleiche Namen beim Kopieren

Gibt es den Namen im Ziel schon, zeigt ein Dialog „Vorhanden“ und „Neu“ nebeneinander
(Größe, Datum, das Größere und Neuere markiert) und bietet:

- **Ersetzen** (nur Datei gegen Datei): Das Neue wird erst vollständig daneben geschrieben,
  dann geht die alte Datei in den Papierkorb. Auf Laufwerken ohne Papierkorb wird überschrieben.
- **Ersetzen, wenn neuer** (nur Datei gegen Datei): ersetzt nur, wenn die neue Datei später geändert
  wurde, sonst wird sie übersprungen.
- **Zusammenführen** (nur Ordner gegen Ordner): Der Inhalt kommt hinein, gleiche Namen darin werden einzeln gefragt.
  Einen ganzen Ordner ersetzen gibt es bewusst nicht.
- **Beide behalten** (Enter): Das Neue heißt „Name (2)“.
- **Überspringen**, **Abbrechen** (Esc, stoppt den Rest des Auftrags).
- **Für alle weiteren Konflikte dieser Art** gilt getrennt für Dateien und für Ordner.
- In denselben Ordner kopiert, entsteht ohne Frage ein Duplikat „Name (2)“.

## Server

Ein eigener Abschnitt in der Seitenleiste, um Dateien zu anderen Rechnern und von dort zu verschieben (kein Terminal).

- **Gespeicherte Server:** Jede Adresse, mit der du dich über **Mit Server verbinden …** verbindest
  (Strg+K: `sftp://`, `ftp://`, `smb://`, `dav://`), kommt in die Liste.
- **Kurznamen aus `~/.ssh/config`** erscheinen von selbst als `sftp://name/` – ssh nimmt Schlüssel und
  Einstellungen von dort, ein Klick verbindet also ohne Passwort und öffnet den persönlichen Ordner
  auf dem Server.
- **Klick:** verbinden (falls nötig) und in der bedienten Spalte öffnen. Verbundene Server haben einen
  Trennen-Knopf und erscheinen nicht noch einmal unter „Laufwerke“.
- **Rechtsklick:** trennen; gespeicherten Server entfernen; Kurznamen ausblenden (er bleibt in
  `~/.ssh/config`). Rechtsklick auf die Überschrift zeigt ausgeblendete wieder.
- **Passwörter** (FTP, SMB …) fragt ein eigener Dialog ab; „Passwort merken“ legt sie im Schlüsselbund
  des Systems ab, nie in einer Datei von Yotun Files.
- Die Übertragung selbst übernimmt GVfs, der Netzdienst des Desktops. Gespeichert in
  `~/.config/yotun-files/server`.

## Sammlungen

Eine Sammlung ist eine selbst benannte Überschrift in der Seitenleiste für Ordner (und einzelne Dateien). Darunter steht nur, wie viele es sind („3 Ordner, 2 Dateien“); der Hinweis beim Darüberfahren nennt sie einzeln.
Sie ist nur eine Ansicht: Nichts wird kopiert oder verschoben, alles bleibt, wo es ist. Löschen oder
Umbenennen in der Gesamtansicht ändert aber die echte Datei.

- **Neue Sammlung …** (unten im Abschnitt) legt sie an und nimmt den Ordner der bedienten Spalte gleich auf.
- **Klick auf die Überschrift** zeigt die Gesamtansicht: alle Dateien aller Ordner zusammen; unter
  jedem Namen steht klein in einer zweiten Zeile der Ordner, in dem er wirklich liegt (in der
  Symbolansicht als Hinweis). Filter, Sortierung und Vorschau gelten über alle Ordner hinweg.
- **Zurück in die echten Ordner:** In der Gesamtansicht hat der Sammlungsname in der Adresszeile ein ▾.
  Es listet die Ordner der Sammlung (bei einer einzelnen Datei deren Ordner) und den persönlichen
  Ordner – ein Klick öffnet den echten Ordner im selben Reiter.
- **Rechtsklick auf die Sammlung:** aktuellen Ordner hinzufügen, aktuellen Ordner entfernen, aktuellen Ordner
  zum Hauptordner machen, umbenennen, löschen (nur die Sammlung, nie Dateien). Löschen geht auch über das ×, das
  beim Darüberfahren rechts an der Sammlung erscheint; vorher kommt immer eine Rückfrage.
- **Hauptordner:** Dorthin gehen F5/F6 aus einer anderen Spalte und F7, wenn die Gesamtansicht offen ist.
  Ohne Festlegung gilt der erste Ordner.
- Gespeichert in `~/.config/yotun-files/sammlungen`.

## Spalten und Reiter

- **Bediente Spalte:** Man erkennt sie am hellen Adressfeld mit feinem Rahmen (im Schema Design in der Akzentfarbe) und an der farbigen Auswahl; in den anderen Spalten ist die Auswahl grau. Die Seitenleiste markiert ihren Ort.
- **Trennlinie** zwischen den Spalten lässt sich ziehen. Die eine Spalte wird so viel größer, wie die andere kleiner wird. Das Verhältnis bleibt gespeichert.
- **Größenregler** unten rechts in jeder Spalte (Symbolgröße, auch Strg+Mausrad).
- **Reiter:** Jede Spalte hat Reiter; jeder Reiter hat eigenen Ordner bzw. eigene Sammlung, Ansicht, Sortierung, versteckte Dateien und Vorschauspalte. Die Reiterleiste steht immer da; beim einzigen Reiter fehlt nur das ×. Reiter lassen sich mit der Maus umsortieren und bekommen per **Rechtsklick** eine Farbe (Rot, Orange, Gelb, Grün, Blau, Lila, Grau); sie zeigt sich im Reiter und als Streifen über der Spalte. Alles bleibt über den Neustart erhalten: `~/.config/yotun-files/einstellungen`.
- **Listenspalten:** Ein Rechtsklick auf einen Spaltenkopf blendet Größe, Geändert und Art ein oder aus, unter „Weitere Spalten“ auch Erstellt, Rechte, Besitzer und Bildmaße. Die weiteren Spalten sind standardmäßig aus. Bildmaße werden nur für sichtbare Bilder gelesen, nicht auf Netzlaufwerken, und lassen sich nicht sortieren. „Standard wiederherstellen“ setzt Reihenfolge und Breiten zurück.
  - Die Köpfe lassen sich per Ziehen umsortieren.
  - **Name** bleibt immer an Platz 1, seine Breite lässt sich ändern.
  - Ziehen an der Grenze zweier Listenspalten ändert nur diese beiden: Die eine wird so viel breiter, wie die andere schmaler wird. Name füllt den übrigen Platz.
  - Ein leerer Ordner sagt „Dieser Ordner ist leer.“, ebenso bei nur versteckten Dateien oder einem Filter ohne Treffer.
  - Reihenfolge, Sichtbarkeit und Breiten merkt sich jeder Reiter.

## Baum, Schrift und Vorschau

- **Baumansicht** (Strg+3): Aufgeklappte Unterordner werden beobachtet und aktualisieren sich selbst, auch mit Git-Zeichen. Was aufgeklappt ist, bleibt dabei offen. Netzlaufwerke werden nicht beobachtet.
- **Schrift wächst mit dem Fenster** (Einstellungen → Darstellung, standardmäßig aus): Ausgangspunkt ist die Fensterbreite beim Einschalten. Größer ziehen macht die Schrift größer, kleiner ziehen kleiner, in 5-%-Schritten von 80 bis 170 %. Ausschalten setzt die Schrift auf normal zurück. Der Knopf **Zurücksetzen** darunter („Schrift auf Systemgröße“) holt die Schrift zurück auf die Systemgröße, ohne die Einstellung auszuschalten: Ab der jetzigen Fensterbreite wächst sie dann wieder mit.
- **Vorschau** nutzt, was das System mitbringt: Bilder über gdk-pixbuf (auch HEIC/WebP, wenn die Lader installiert sind), PDF über `pdftoppm`/`pdfinfo` (poppler-utils), Video/Audio über GStreamer, Angaben zu Medien über `ffprobe`. Vorschaubilder der Symbolansicht liegen im gemeinsamen Speicher `~/.cache/thumbnails` (freedesktop) – geteilt mit anderen Dateimanagern.

## Design, Arbeitsbereiche, Mittelleiste

- **Farbschema** (Einstellungen → Darstellung → Farben): „Design“ mit ruhigen Flächen und einer Akzentfarbe (Orange, Grün, Blau, Lila, Rot, Graphit), hell oder dunkel wie das System oder fest gewählt. „Grau“ nimmt alle Farben aus dem System-Theme.
- **Eigene Optik:** `~/.config/yotun-files/style.css` (GTK-CSS, wird zuletzt geladen).
- **Datei-Symbole:** bunt und selbst gezeichnet (farbige Marken je Dateiart, Ordner mit Zeichen passend zum Namen, z. B. Zahnrad bei „config“) oder die des System-Themes.
- **Fensterknöpfe:** schlicht (– □ ×) oder als Ampel wie beim Mac.
- **Eine Zeile je Spalte:** Zurück, Vor (Alt+→), Hoch (Alt+↑), das Adressfeld, der Ansichtsknopf (Liste, Baum, Symbole) und das Menü „⋮“ (Neuer Reiter, Pfad eingeben, Versteckte Dateien, Vorschauspalte, Ordnergrößen). Im Adressfeld liegen der klickbare Pfad, der Trichter und der Favoritenstern. Der Trichter (oder Strg+F, oder Tippen, wenn Tippen filtert) öffnet den Filter direkt hinter dem letzten Ordner des Pfads – „… › Ordner › Filter“, denn er grenzt genau diesen Ordner ein; Esc schließt ihn. Sortieren: Klick auf einen Spaltenkopf (nochmal für die andere Richtung).
- **Farbgewichtung:** Die markierte Datei ist das einzige große dunkle Element. Das Adressfeld der bedienten Spalte ist hell mit feinem Rahmen (im Design-Schema in der Akzentfarbe), die anderen gedämpft; der aktive Reiter ist weiß, inaktive gedämpft; der aktive Arbeitsbereich ist eine helle Pille mit Rahmen. Das gilt im Grau-Schema, für jede Akzentfarbe und im Dunkelmodus.
- **Reiter** je Spalte sind kompakt und immer sichtbar, mit „+“ daneben.
- **Arbeitsbereiche** speichern die ganze Ansicht unter einem Namen: alle Spalten mit ihren Reitern, die Zahl der Spalten und die Teilung. Sie stehen in einer eigenen Zeile über den Listen, vorn ein kleines Symbol; der aktive ist eine helle Pille mit Rahmen. Unter Einstellungen → Fensteraufbau lassen sie sich abschalten (ebenso die Reiter) oder in die Titelleiste legen, was eine Zeile spart – die Spaltenwahl zieht mit. Der erste heißt „Standard“ (englisch „Default“). Jeder merkt sich laufend seinen letzten Stand. „+“ speichert die jetzige Ansicht als neuen Arbeitsbereich, Rechtsklick benennt um oder löscht nach einer Rückfrage (nur die gespeicherte Ansicht, nie Dateien). Auch der letzte lässt sich löschen: An seine Stelle tritt „Standard“ mit der jetzigen Ansicht. Ablage: `~/.config/yotun-files/arbeitsbereiche`.
- **Mittelleiste** zwischen den Spalten: → / ← verschieben einen markierten Eintrag in Pfeilrichtung, » / « mehrere. Die Knöpfe sind nur bedienbar, wenn die Auswahl passt. Darunter Kopieren und Verschieben zur anderen Seite (wie F5/F6) und Seiten tauschen. Die Leiste lässt sich ziehen wie die Trennlinie.
- **Listenspalte „Typ“** mit Kürzeln (ORD, PDF, JPG …), standardmäßig aus.
- **F-Tasten:** Einstellungen → Fensteraufbau → Funktionstasten (oder Menü oben rechts → „Funktionstasten unten“). Drei Varianten: F-Taste und Beschriftung, Symbol und F-Taste, oder Symbol, F-Taste und Beschriftung. „Leiste“: eine Leiste über das ganze Fenster (wirkt auf die bediente Spalte) oder unter jeder Spalte eine eigene (wirkt auf diese Spalte). Ist eine Spalte zu schmal für die Wörter, zeigt ihre Leiste Symbol und F-Taste; das Wort steht im Hinweis.
- **Spalten** (höchstens drei): Wahl ▯ │ ▯▯ │ ▯▯▯ am rechten Ende der Arbeitsbereichs-Zeile über den Listen – ein Klick für eine, zwei oder drei Spalten; die aktuelle Zahl ist hervorgehoben. Beim Öffnen der dritten werden alle drei gleich breit; zwischen zweiter und dritter sitzt eine eigene Mittelleiste. F5/F6 gehen bei drei Spalten zur zuletzt bedienten anderen; Tab wechselt reihum. Gespeichert je Arbeitsbereich.
- **Lange Pfade:** Das erste Element (Haus oder Laufwerk) und das Ende des Pfads bleiben immer ganz; Ordner dazwischen fallen hinter „…“ weg (Klick: Liste dieser Ordner). Nichts wird halb abgeschnitten; in sehr schmalen Spalten steht nur der aktuelle Ordner.

## Lizenz

Copyright © 2026 balko16

Diese Version von Yotun Files (1.1.0) ist freie Software: Du darfst sie nach den Bedingungen der GNU General Public License,
wie von der Free Software Foundation veröffentlicht, Version 3 oder (nach deiner Wahl) jeder späteren
Version, weitergeben und verändern. Sie kommt OHNE JEDE GEWÄHRLEISTUNG – siehe [LICENSE](LICENSE)
(englischer Originaltext). Im Programm: Einstellungen → Über Yotun Files.

Die Lizenz gilt für die jeweils veröffentlichte Version. Spätere Versionen können unter einer anderen
Lizenz erscheinen. Eine bereits unter der GPL veröffentlichte Version bleibt unter ihren Bedingungen
nutzbar.

Der Name „Yotun Files“ und sein Logo gehören dem Urheber und fallen nicht unter
die Lizenz – siehe [TRADEMARKS.md](TRADEMARKS.md).

## Mitmachen

Ideen und Fehlermeldungen sind als Issue willkommen. Code-Beiträge (Pull Requests) werden derzeit
nicht angenommen – siehe [CONTRIBUTING.md](CONTRIBUTING.md).
