# Fotoviewer

Ein schneller, schlanker Fotoviewer für Windows – geschrieben in Rust, mit eingebautem Bearbeitungsmodus.

![Icon](assets/icon256.png)

## Funktionen

**Betrachten**
- Sehr schnelles Öffnen, Nachbarbilder werden im Hintergrund vorgeladen
- Zoom per Mausrad, Verschieben, Einpassen, 100 %-Ansicht
- Durchblättern im Ordner, Filmstreifen, Diashow, Vollbild
- Info-Leiste mit Dateidaten und Kamera-Infos (EXIF)
- Papierkorb (Entf), Bild kopieren (Strg+C), Drag & Drop
- Formate: JPG, PNG, GIF (erstes Bild), BMP, WebP, TIFF, ICO, TGA

**Bearbeiten**
- Anpassen: Belichtung, Kontrast, Lichter, Schatten, Sättigung, Wärme, Tönung, Schärfe
- Filter, Zuschneiden (mit Seitenverhältnissen), Drehen und Spiegeln
- Zensieren (Verpixeln, Weichzeichnen, schwarzer Balken)
- Zeichnen, Formen (Pfeil, Linie, Rechteck, Oval) und Text
- Rückgängig / Wiederholen, Speichern oder Speichern unter …

## Installation

Das Setup gibt es unter **Releases**. Es registriert den Fotoviewer in Windows; danach unter *Einstellungen → Apps → Standard-Apps* „Fotoviewer“ als Standard für Fotos wählen (Windows erlaubt es Programmen nicht, sich selbst als Standard zu setzen).

## Tastenkürzel

| Taste | Aktion |
|---|---|
| ← / → | Vorheriges / nächstes Bild |
| Mausrad | Zoomen |
| 0 / 1 | Einpassen / Originalgröße |
| F11 / F | Vollbild |
| I / T / S | Info / Filmstreifen / Diashow |
| E / R | Bearbeiten / nach rechts drehen |
| Entf | In den Papierkorb |
| Strg+O / Strg+C | Öffnen / Kopieren |
| Strg+Z / Strg+Y | Rückgängig / Wiederholen (Bearbeiten) |
| Strg+S | Speichern (Bearbeiten) |

## Selbst bauen

Voraussetzung: Rust (stable). Unter Windows:

```
cargo build --release
```

Das Setup baut man mit [NSIS](https://nsis.sourceforge.io): `fotoviewer.exe` nach `dist/` kopieren und `installer/setup.nsi` kompilieren.

## Lizenz

[Mozilla Public License 2.0](LICENSE). Lizenzen der verwendeten Bibliotheken: [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).
