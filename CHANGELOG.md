# Changelog

## Unreleased

## v0.1.4 build 112820261 · November 28, 2026 · alpha

A big step up: a new look, faster start-up, long-range forecasts, hundreds more graphics filled
with real NOAA data, and new tools for building and running shows.

### New look

- **New logo and app icon,** and a higher-contrast interface: panels, cards and buttons are easier
  to tell apart, with OpenWX orange for the main actions. New stations start with the "OpenWX
  Orange" on-air theme ("OpenWX Cyan" is still available).

### Forecasts and maps

- **Long-range forecast maps:** out to 16 days with GFS, 11 days with the NBM and 10 days with
  ECMWF and GEM. Pick the length from the Range menu on the forecast timeline.
- **Every forecast model is available:** GFS, RRFS, HRRR, NBM, ECMWF, ICON, GEM and a Best blend,
  all from official sources. RRFS replaces the retired NAM.
- **Model maps fill with live data:** temperature, dew point, wind, gusts, clouds, feels-like,
  instability, rain and snow, county by county, as single maps, loops and 4-panel timelines.
- **Air quality and smoke from NOAA,** with the EPA Air Quality Index.
- **Radar-estimated rain totals** for the past 24 hours to 7 days.
- **Locator map:** when the map is zoomed in, a small map in the corner shows where you are.
- **NOAA Weather Radio:** add your local NWR stream in Settings > Audio and listen from the title
  bar. It can also go on air by itself during warnings in your area.

### Graphics

- **Over 3,000 catalog graphics now show real data,** including:
  - Winter storm severity maps.
  - Tornado history: the strongest on record, tornadoes by county, this year against the average,
    Tornado Alley vs Dixie Alley, and an "on this date" card.
  - Year comparisons: this year against every year on record for tornadoes, rain, snow and heat,
    with top-10 rankings and the most similar past years.
  - Climate history: White Christmas odds and month, season and year in review.
  - Severe, fire, flood and winter outlooks, storm report maps, drought, rivers and power outages.
- **New cards:** farm forecasts (spray window, livestock heat stress), event forecasts (Friday
  night football, Sunday morning, school bus), a Live Now promo and YouTube thumbnail, Today's
  Headlines, Meet the Forecaster and a Starting Soon countdown.
- **Holiday cards** now also come in portrait (stories and reels) and square sizes.
- **7-day and 3-day forecasts** in the catalog match the main 7-Day Forecast design.
- **County maps show the neighbouring counties** so viewers can see where the county is.
- **Library previews appear instantly** using example data. Graphics added to a show or taken to
  air always use live data.
- **Find and replace** a sponsor name, phone number or slogan across every graphic and show.
- **Export as PDF or CSV** to print, email or share the data behind a graphic.

### Shows and on-air

- **Map scenes play the radar loop** in a show, or can be set to a still of the latest frame.
- **Fit a show to 60, 90 or 120 seconds** for Shorts and Reels, and **copy YouTube chapters**
  from the rundown.
- **Timed takes** can repeat every hour or on weekdays.
- **Choose the output frame rate:** 29.97, 30, 59.94 or 60.
- **Line-up test:** a BARS button puts colour bars and tone on Program.
- **As-run log:** a daily record of everything that went to air, for sponsors and storm days.
- **Custom keyboard shortcuts** in Settings > Output.
- **Caption and hashtag templates** for Discord and Slack posts, and alt text on every published
  graphic.
- **Morning prep sheet:** one printable page with alerts, the forecast, records and sunrise.
- **Forecast change alerts** when a new model run shifts the local forecast a lot.
- **Show files:** double-click a show file to open it in OpenWX Broadcasting.

### Improvements and fixes

- Faster, steadier start-up, smoother Program output and less waiting for map data.
- Windows reopen on the monitor and at the size you left them.
- Update notice in the title bar and status bar, with the notes for every version you skipped.
- Tidier Graphics Studio categories and better search results.
- Removed a regional traffic feed that only worked in one state; road closures you add yourself
  still show.
- macOS installer build fixed.
- Many smaller fixes.

## v0.1.3 build 112520261 · November 25, 2026 · alpha

Linux and macOS builds, the microphone off by default, NOAA-only Winter Studio, quieter logs,
and the graphics from CrowdedWX build 112420261.

### New

- **Linux and macOS (best effort):** OpenWX builds for Linux (.AppImage and .deb) and macOS (.dmg,
  not from the App Store; approve it once in Privacy & Security). On Linux and macOS the app tells
  you when an update is out and opens the download page; Windows still installs updates itself.
- **Graphics from CrowdedWX build 112420261:** more model graphics (ensembles and extra fields),
  reference tables, and the full graphics catalog, so OpenWX now has the same 11,487 graphics set
  entries as CrowdedWX. Many catalog entries don't have a data feed hooked up yet and show "Data
  not available yet"; those are being filled in next. Sample text uses made-up place names.

### Fixed

- **The microphone is off until you turn it on:** Settings > Audio has an "Off (not listening)"
  choice, which is the default. Picking a microphone turns it on.
- **Winter Studio reads NOAA only:** snow and ice come from HRRR where it covers your area,
  otherwise GFS. The model comparison shows GFS and HRRR.
- **Fewer repeated warnings:** a feed the relay won't serve is read directly for the rest of the
  session and noted once in the log, instead of a warning for every station and map tile.
- **Airport delays** are read straight from the FAA when the relay can't get them.
- **Stations with no recent report** no longer fill the log with warnings.

## v0.1.2 build 112320262 · November 23, 2026 · alpha

Second build of the day: the fixes from CrowdedWX build 112320261.

### Fixed

- **Model maps load even when the relay is busy:** each NOAA model file is tried up to four times
  before it counts as failed, and if a later hour still fails the map ends at the hour before it
  instead of showing no data at all.
- **Drought monitor:** its legend shows on air even with the radar on, and the drought shapes are
  drawn once and reused instead of every frame (the map lagged while drought was on).
- **Show map scenes no longer take over Map Studio:** after a show has played or previewed a map
  scene, going back to Map Studio puts your own map back. "Load into Map Studio" still loads the
  scene on purpose.
- **Show export no longer freezes the app:** the video is finished in the background. Keep the app
  open until it says the recording is saved, or the MP4 will be cut short.

## v0.1.2 build 112320261 · November 23, 2026 · alpha

Builds are now numbered by date like CrowdedWX: month, day, year, then the build of that day
(112320261 = November 23, 2026, first build).

### New

- **Updates from GitHub:** the app checks the releases at
  https://github.com/jdc20181/OpenWXBroadcasting/releases. Stable takes the newest full release
  (or the newest prerelease while OpenWX is in alpha); Beta takes the newest release of any kind.
  Updates are signed with OpenWX's own key and checked before they install. Builds 1 to 3 pointed
  at a repository address that doesn't exist, so they never found an update; their saved setting
  is moved over automatically.
- **Graphics from CrowdedWX build 112020261 and the batches since:** model presentation graphics,
  community cards (birthday and shout-out, pet forecast) and producer story cards, plus the winter
  and seasonal outlook graphics: El Niño / La Niña status from NOAA CPC, an editable Our Winter
  Outlook card, and CPC monthly and 3-month temperature and precipitation outlooks for your region,
  state and multi-state area (16:9, portrait, square and overlay).

### Fixed

- **Distorted audio:** music, scene audio and alert tones now share one output that runs through a
  peak limiter, so several playing at once, or a volume above 100%, no longer clip.
- **Map Studio model data comes only from NOAA's own model files.** The model picker offers HRRR
  and GFS. HRRR is used on state- and region-size views; wider views, precipitation type and the
  winter and severe ingredients use NOAA GFS, and the loading message names the model actually
  used. If an HRRR file is missing, the map shows GFS for 30 minutes before trying HRRR again.
- **Big NOAA files and relay hiccups:** the SPC tornado database and full-detail WPC rainfall
  contours are read straight from NOAA, and when the relay can't serve any other public NOAA/NWS
  feed (an error, a path it doesn't support, or no answer), the app reads that feed directly and logs a warning.
- **Tornado history graphics** read SPC's current tornado database again (IDs since 2007 are text).

### Changed

- Dependencies updated to their current releases (reqwest 0.13, resvg 0.50 and tiny-skia 0.12,
  gpui-kit 0.10, rfd 0.18, minisign-verify 0.3, sha2 0.11, the GRIB, NetCDF and HDF5 readers, and the
  rest).

## v0.1.0 build 3 · November 20, 2026 · alpha

### New

- **Graphics from CrowdedWX build 111620261:** Forecast Editor cards, Multi-Day Forecast cards,
  Season Countdown cards and Viewer cards, plus updates to holiday forecasts, model maps, town
  forecast maps and weather-word graphics. New graphics now come over with
  `tools/sync-crowdedwx.py` (`docs/crowdedwx-sync.md`).

### Fixed

- **Rain, snow or wintry mix map:** town plates read RAIN, MIX or SNOW instead of a 0 or 1 code,
  and dry towns get no plate.
- Large public files (full-detail WPC rainfall contours) are no longer cut off at 16 MB.
- **Choppy music:** tracks are read into memory before they play and audio outputs use a roomier
  buffer, so playback holds up while the map is busy.
- **Holiday graphics:** the plain holiday-forecast panels no longer crowd the designed Holidays cards
  out of Graphics Studio.

### Changed

- **Licence clarified:** using OpenWX is free for everyone, including businesses, studios and
  pages that earn money from their coverage. The Commercial Waiver covers selling the software
  itself (selling it, charging for access, bundling it into a paid product, reselling it as a
  service), whether or not the source is shared.
- No GitHub Actions or Dependabot: nothing runs on GitHub; builds and tests run locally.
- `docs/licensing.md` credits third-party projects with links to their own licences.

## v0.1.0 build 2 · November 18, 2026 · test build

### Fixed

- The title bar wordmark read "CROWDEDWX BROADCASTER"; it now reads "OPENWX BROADCASTING". The
  built-in fallback logo, the map watermark and the default MOS ID are OpenWX too.

### New

- **Radar server setting** (Settings > Weather, "On this PC" backend). Radar composites come
  from LibreWXR; leave it blank for the public API or enter your own LibreWXR server.
- **Licence: OpenWX License 1.0** (`LICENSE`). Free to use, including for businesses and pages
  that earn money from their coverage, and free to change and share under the same licence.
  Selling the software itself needs a Commercial Waiver (a donation of US $500 or more).

## v0.1.0 build 1 · November 17, 2026 · first test build

The first OpenWX Broadcasting build, forked from CrowdedWX Broadcaster v0.1.9 (build 111620261)
and made station-neutral.

### New

- **Built-in backend (OpenWX Relay).** The app starts its own relay on this PC (127.0.0.1, port
  8737 or the next free one): no website or server needed. Rust port of the fixed-provider
  relay, plus current conditions and forecast, SPC outlooks (days 1-8), radar and satellite
  composites, storm cells and GOES lightning.
- **Backend choice** in Settings > Weather: On this PC (default), Hosted server, or Direct, with
  a "Check the weather feeds" button (green/red per source).
- **First-run setup wizard**: station name and tagline, NWS contact, state, counties (from the
  NWS county list), main city (the map centres there), coverage-area name, backend and a feed
  check. Run it again from Settings > Weather.
- **`openwx` command-line tool**: `setup` (the same questions in a terminal), `status`,
  `weather`, `alerts`, and `mcp`, an MCP server with tools (station, conditions and forecast,
  alerts, SPC outlook, feed check, set region, set identity) and prompts (forecast post, severe
  briefing, show rundown, station setup) for Claude and other assistants. `prompts/` holds a
  prompt library.
- **`openwx-relay` server** for stations that host their own relay: `setup`, `check`, `token`;
  access-token gate (`https://server/t/<token>`); refuses to listen publicly without a token.
- **Server install script** (`server/install.sh`): install, update with automatic rollback,
  setup, status, logs and uninstall on any systemd Linux; checksum-verified downloads;
  hardened service. Docker image and compose file.
- **Requests carry the station's contact** in the User-Agent, as the NWS asks.

### Changed from CrowdedWX

- Names, folders and window titles: OpenWX Broadcasting (`%APPDATA%\OpenWXBroadcasting`,
  `Documents\OpenWXBroadcasting`). New brand icon and wordmark.
- Neutral defaults: no station, town, county or bookmarks until setup; home starts at the
  centre of the contiguous U.S.
- Website-only features (site sign-in, sponsor import, studio bridge) are hidden unless
  `site_integration` is turned on.
- The update feed points at GitHub Releases. OpenWX's own signing key is made in the updater
  phase (`openwx-release keygen`); until then this build finds no updates.

### Known gaps

- Facebook posting dashboard, GitHub bug reports and the four app themes are planned (see
  `PLAN.md`).
- Some features still read Open-Meteo through the relay (free for non-commercial use only).
- Road conditions (INDOT) and the website's own lightning feed are not part of OpenWX.
