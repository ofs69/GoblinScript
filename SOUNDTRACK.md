# GoblinScript soundtrack

The playlist contains **45 identified tracks**. IDs follow the soundtrack numbering, which skips 07. Playback order is shuffled.

The window shows the titles and artists from `soundtrack.tsv`, which names each file by its content.

The credit names a performer commonly associated with the song or a composer. A MIDI arrangement can represent several recordings of the same song. Where the source identifies only an arranger, the table says so.

| ID | Title | Artist or composer | Title evidence |
|---|---|---|---|
| 01 | Baka Mitai | [Mitsuharu Fukuyama & Ryosuke Horii](https://www.easysong.com/search/songs/song-copyright-holder-information.aspx?s=2085992) (songwriters) | MIDI metadata |
| 02 | Blue Bird | Ikimono-gakari | MIDI metadata |
| 03 | Clair de lune | Claude Debussy | Lakh checksum |
| 04 | Fly Me to the Moon | Bart Howard (composer) | Lakh checksum |
| 05 | Mii Channel Theme | Kazumi Totaka | Lakh checksum |
| 06 | All Star | Smash Mouth | MIDI metadata |
| 08 | Frozen | Madonna | MIDI metadata |
| 09 | My Way | Frank Sinatra | MIDI metadata |
| 10 | Can't Take My Eyes Off You | Frankie Valli | MIDI metadata |
| 11 | Jiyuu no Tsubasa | Linked Horizon | Lakh checksum |
| 12 | A Cruel Angel's Thesis | Yoko Takahashi | Lakh checksum |
| 13 | Minato Mura (Village Harbor) | Kōhei Tanaka | Lakh checksum |
| 14 | I Want It That Way | Backstreet Boys | MIDI metadata |
| 15 | One Piece Medley | K. Watchrasupat (arranger) | MIDI metadata |
| 16 | Dragonborn | Jeremy Soule | Lakh checksum |
| 17 | My Heart Will Go On | Céline Dion | Lakh checksum |
| 18 | Merry-Go-Round of Life (人生のメリーゴーランド) | Joe Hisaishi | MIDI metadata |
| 19 | In the Hall of the Mountain King | Edvard Grieg | Lakh checksum |
| 20 | Rasputin | Boney M. | Lakh checksum |
| 21 | Main Theme of Final Fantasy VII | Nobuo Uematsu | Lakh checksum |
| 22 | [The Name of Life (いのちの名前)](https://www.japanese-song.com/the-name-of-life/) | Joe Hisaishi | MIDI metadata |
| 23 | Don't Stop Believin' | Journey | Lakh checksum |
| 24 | Lilium | [Kayo Konishi & Yukio Kondō](https://musicbrainz.org/release/6a8ed02b-5af0-4bc4-8883-17292f67ba23) | MIDI metadata |
| 25 | Mr. Blue Sky | Electric Light Orchestra | Lakh checksum |
| 26 | I'm Still Standing | Elton John | Lakh checksum |
| 27 | I Really Want to Stay at Your House | Rosa Walton & Hallie Coggins | Identical quartet file |
| 28 | [The Champions (National Aerobic Championship)](https://nacaerobicchampionship.com/champions-opening-and-anthem/) | Ty Parr | MIDI metadata |
| 29 | Tank! | Seatbelts / Yoko Kanno | Arrangement match, **confirmed by ear** |
| 30 | Caribbean Blue | Enya | Lakh checksum |
| 31 | Fireflies | Owl City | Lakh checksum |
| 32 | Barbie Girl | Aqua | MIDI metadata |
| 33 | Just the Two of Us | Grover Washington Jr. feat. Bill Withers | Lakh checksum |
| 34 | We Didn't Start the Fire | Billy Joel | Lakh checksum |
| 35 | Assassin's Creed Rogue Main Theme | Elitsa Alexandrova | Lakh checksum |
| 36 | Running in the 90s | Max Coveri | MIDI metadata |
| 37 | Déjà Vu | Dave Rodgers | MIDI metadata |
| 38 | We Built This City | Starship | MIDI metadata |
| 39 | Take Five | The Dave Brubeck Quartet / Paul Desmond | MIDI metadata |
| 40 | Beneath the Mask | Lyn / Shoji Meguro | Melody match, **confirmed by ear** |
| 41 | Rivers in the Desert | Lyn / Shoji Meguro | Arrangement match, **confirmed by ear** |
| 42 | Stairway to Heaven | Led Zeppelin | MIDI metadata |
| 43 | Out of Touch | Daryl Hall & John Oates | Lakh checksum |
| 44 | Self Control | Laura Branigan (likely version) | Lakh checksum |
| 45 | Steppin' Out | Joe Jackson | Lakh checksum, **confirmed by ear** |
| 46 | He's a Pirate | Klaus Badelt | MIDI metadata |

## Identification notes

Embedded MIDI text provided 19 titles. Another 22 files matched checksums in Colin Raffel's [Lakh MIDI Dataset](https://colinraffel.com/projects/lmd/). The catalog labels identify likely titles but can contain errors. [Raffel's thesis](https://colinraffel.com/publications/thesis.pdf) describes the dataset and matching methods.

Four tracks used other evidence.

- **27** matched [SnowTheBard's quartet arrangement](https://ffxivbard.com/song/2885) byte for byte, including all 1,896 note starts.
- **29** matched the [Tank! arrangement](https://www.midishow.com/zh-tw/midi/tank-midi-download-151468) in file size, instrumentation, tempo (138 BPM) and note count (4,384).
- **40** matched the [G minor intro and chord progression](https://www.hooktheory.com/theorytab/view/shoji-meguro/persona-5---beneath-the-mask) and the [vocal melody](https://vgleadsheets.com/assets/sheets/Vocals/Persona%205%20-%20Beneath%20the%20Mask.pdf). The MIDI uses double time at 148 BPM, equivalent to the lead sheet's 74 BPM.
- **41** matched the [Rivers in the Desert arrangement](https://www.midishow.com/en/midi/71660.html) at 130 BPM across 16 tracks, with 5,592 note starts and matching counts for individual instruments.
