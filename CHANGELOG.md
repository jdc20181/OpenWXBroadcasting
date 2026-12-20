# Changelog

## v0.1.8 build 121820261 · December 18, 2026 · alpha

This is a big one: a new home page, every map and graphics theme shown as a picture, a music
library, and a lot fewer pauses. The download is larger than before because the music now comes
with it.

### New

**Getting around**

- **Weather Desk, the new home page:** OpenWX opens here instead of on the map. Pick up where you
  left off, jump to live radar, map layers, graphics or a show, and open every tool from one place.
  Severe and Winter are tabs inside it. After a crash, your last session comes back by itself after
  a minute.
- **Built-in help:** press F1 (or Help in the status bar) for a short how-to page about the tab
  you're on. You can search every page.
- **Exports button:** your exports and recordings are one click away in the top bar.

**Maps**

- **Pick a map by its picture:** the new Map layers panel in Map Studio shows over 100 maps as
  pictures, grouped by radar, severe, winter and more. Search, star your favorites, or expand it to
  see them all. It replaces the Data Discovery tab and has maps that tab never had.
- **Chance of snow or ice:** shade the map by the chance of 0.1" or more (up to 24") over the next
  24, 48 or 72 hours, with percentages for your towns. Chance maps for rain, snow and ice can use
  NOAA's forecasters or a set of 31 NOAA computer forecasts.
- **Two more forecast models:** RAP, updated every hour, and RRFS 3 km, NOAA's newest
  high-detail model. Both have their own future radar.
- **Weather fronts for days 4 to 7**, from NOAA's Weather Prediction Center.

**Graphics**

- **More themes:** a new panel in Graphics Studio shows every theme as a picture. Click one and all
  your graphics change to it. Six new themes join the list: Glass, Minimal, Spring, Summer, Fall
  and Tropical.
- **A new toolbar in Graphics Studio:** Home, Insert, Layer, Animate, Data and Output tabs with big
  labeled buttons, like Map Studio. Your graphic gets more room, too: there is one editing panel on
  the right, and it folds away.
- **Fill in counties by hand:** on county maps such as snow arrival and risk maps, pick a color and
  click a county to change it. Your changes are saved with the graphic.
- **3D storms and 3D objects:** new animated diagrams show a small cloud growing into a
  thunderstorm, a supercell, rain and snow clouds, and a flood rising around houses, cars and trees.
  You can also bring your own 3D model (.glb file).
- **Compare forecasts side by side:** new graphics show next week's highs and rain from the
  American, European and German models, and how much 31 NOAA forecasts agree with each other.

**Shows and streaming**

- **Music library:** the new Music tab in Media has 54 free tracks, 49 of them new. Each one shows
  its title, artist, genre, mood and length. Listen from the list, star your favorites, and filter
  by use, genre or season. Many come from chosic.com (thank you!).
- **Choose music without losing your place:** the music list for shows and scenes now opens on the
  right instead of pushing the preview down.
- **YouTube title and description:** the Show tab writes them for today's show, ready to paste, and
  opens the YouTube upload page.
- **"Watching now" counter:** while you stream to YouTube with your live link set, a small LIVE
  badge shows how many people are watching. It hides itself when you're not live.

### Improved

- **Faster graphics:** full-screen graphics draw two to three times faster, so playback is smoother.
  Weather icons look a little sharper.
- **Fewer freezes and pauses:** saving, exporting and cleanup now happen in the background. OpenWX
  stays responsive right after it opens and while you edit in Winter Studio.
- **Many more snow graphics fill in:** snow maps for every model, snow and ice together, storm
  totals, snow ranges, and best and worst case snow. If no snow is expected, the graphic says so.
- **A roomier Winter Studio:** options open in a panel on the right that folds away, so the map
  keeps its full size. Each labeled zone you draw gets its own line in the legend.
- **Toolbars fit smaller windows:** buttons move onto a second row instead of hiding, and their
  labels are no longer cut off.
- **Holiday Countdown** includes the first day of each season.
- **The Windows installer** has OpenWX artwork.

### Fixed

- **Warning boxes on the map** keep long area names inside the box.
- **Snow arrival maps** no longer leave gaps in counties surrounded by snow.
- **Forecast maps load more reliably:** OpenWX now gets NOAA's model files straight from NOAA first.
- **Choosing the German ICON model** no longer freezes the app when it isn't available. You get a
  short message instead.
- **One bad picture no longer closes the app:** it shows "couldn't draw" and OpenWX stays open.
- **If OpenWX closes twice right after opening the same tab,** it starts on Weather Desk next time
  and tells you which tab it was.
- **Music stops when the show ends,** fading out with the last scene.
- **Closing OpenWX really closes it:** no music or hidden program keeps running. If a video is still
  being made, it asks whether to finish it first.
- **Downloads stay on the drive you installed to,** so a second drive is used instead of filling up
  your main one.
- **Winter maps and the power outage map use your own state.** They used to start on Indiana no
  matter where you are. Maps you have already worked on stay as they are.
- **Publishing only lists places you can use.** A choice meant for one website no longer shows.
- **Winter Studio:** messages show on every tab, the model beside the map loads by itself, and
  clearing your painting can be undone.
- **The Winter theme** colors its panels too. They used to stay navy.
- **Graphics with more than one view,** such as Top Tornado Years, no longer draw both views on top
  of each other in posts and videos.
- **Tornadoes Year to Date** no longer says "Data not available yet" twice.
- **Icons in Graphics Studio** no longer fail to load.
- **Backend improvements.**

## v0.1.7 build 121320261 · December 13, 2026 · alpha

### New

- **Storm top trend:** click a storm on the map to see how tall it is and whether it's growing or
  shrinking over the last hour. A new Storm Top Trend graphic shows the strongest nearby storm.
- **Forecast models load much faster:** model data you've already downloaded is kept, so models
  show right away when you open the app, and refreshing only downloads what's new.
- **Smooth radar loops:** turn on "Smooth loop" in Map Studio's loop settings and radar loops glide
  from one picture to the next instead of jumping. It's off until you turn it on.
- **Radar Coverage Gaps map:** a new graphic shows how high the radar can see over each town, so
  viewers understand why low parts of storms can be missed far from a radar.

- **Storm-relative velocity loop:** play the last hour of storm-relative velocity as a loop
  from the Radar tab, to spot rotation as storms move.

- **Higher radar tilts:** look higher up into storms. Pick the 2nd, 3rd or 4th radar tilt for
  single-site reflectivity, velocity, CC and ZDR in Map Studio's Radar tab.

- **Tilted 3D map view:** tilt and turn the map in Map Studio (Home tab, "3D view") for a
  look across the land toward the horizon. The camera glides smoothly between views, and the
  title, legend and clock stay easy to read on top.

- **Rain maps:** new graphics show how much rain fell this month, in the past 7 days and in the
  last storm (3 days), from the National Weather Service's rain gauge and radar analysis, with
  amounts for your towns.
- **Rain forecast and Tropical Rain Outlook:** a 7-day rain forecast map from NOAA, plus a tropical
  version that names the active storm, or says there are no active storms.

- **Themes:** pick a look for all your graphics at once in Settings > Branding (or the Theme
  buttons in Graphics Studio). Six to start: Classic, Modern, Light, High contrast, Winter and
  Severe. Colours, panels and backgrounds change together; weather colours like radar, alerts
  and legends never do. Text that would be hard to read switches to black or white. Themes are
  small files, so you can share one with another station.
- Step numbers on safety cards are easier to read.

- **"Chance of" maps:** new Chance of Snow, Ice and Rain graphics shade your area by the chance of
  getting more than an amount you pick (for example 2" of snow) over the next 1, 2 or 3 days, with
  each town's percentage, a legend and the date. Data comes straight from NOAA.
- **Hail, rotation and radar rain maps:** new graphics show the largest hail detected in the past
  day, where storms had rotation, and how much rain radar estimates fell over the past 1 or 3
  days, with town values.
- **Show tab toolbar:** the Show tab now has a toolbar with tabs across the top, like Map Studio
  (Show, Run, Scene, Music, Export, Outputs, Captions, Schedule, Automation), instead of the long
  list down the left. The preview gets the extra room.
- **Winter Studio toolbar:** Winter Studio gets the same kind of toolbar, so the big left sidebar
  is gone.
- **Easier-to-read buttons:** main actions are green, and buttons that remove something, end
  something or put it on air are red.
- **More shapes:** Map Studio can now draw straight lines, and the Home tab has the line, circle
  and box tools one click away.

### Fixed

- **Winter Studio no longer closes the app** when you pick the Box, Circle or Arrow tool, and it
  opens normally again if that happened to you.
- **A problem in one graphic can't close the app any more.** The part that failed is left out and
  everything else keeps drawing.
- **Easier clearing:** Winter Studio has "Clear map", "Clear drawings" and "Remove last shape", with
  "Put back" if you change your mind. Map Studio has "Clear drawings" on the Home tab.
- **Fewer error messages** when weather data is slow for a moment. The app tries again by itself and
  tells you only if the problem lasts.
- **Turning a model off:** a red "Model off" button now sits first on Map Studio's Forecast tab. It
  stops the model and brings the live radar back. "Reset map" also brings the radar back.
- The radar's "Clear air" button is now called "Hide weak echoes", which is what it does.
- Clearer button names in Graphics Studio ("New full screen", "New overlay", "Play animation").
- Pausing a show now also pauses the map animation on air.
- County lines and town names were missing from the stream, even though they showed in the app.
  They're back.

## v0.1.6 build 121220261 · December 12, 2026 · alpha

### New

- **Your broadcast keeps going if the studio has a problem:** Program, Go Live and recordings
  now run separately from the editing studio. If the studio freezes, crashes or is closed, the
  Program window, the stream and the recording keep playing (clock, crawl and graphics included),
  and the studio reconnects when it comes back. A recording is always saved, never left broken.
  This is on by default and can be turned off in Settings > On-air & output.
- **Radar CC and ZDR:** single-site radar has two new dual-pol products. Correlation Coefficient
  shows the tornado debris signature (a low-CC spot inside a rotation couplet); Differential
  Reflectivity helps tell big raindrops from hail. Each has its own legend and updates every two
  minutes. Find them in the Single site product list or in Data Discovery.
- **"When will it arrive?" maps:** two new graphics show, county by county, when the forecast
  model brings snow (or the change to snow) or rain, in three time windows like "7A-12P", with a
  calendar date and the model named. They update with each new model run.
- **Draw boxes, circles and arrows:** Winter Studio can now draw boxes, circles and labelled
  arrows on a map as well as free-form areas, and Map Studio has a new Box tool next to Circle
  and Arrow.
- **Severe & Winter in one place:** the Severe Center and Winter Studio now share one tab, with
  Severe Weather and Winter Weather tabs inside it.
- **Winter Studio toolbar:** Winter Studio has a toolbar like Map Studio's, with painting,
  drawing, model and output tools one click away.
- **See the model while you make a winter map:** Winter Studio's "Show model beside" plays a
  forecast model (snowfall, ice or simulated radar) next to your map, over the same counties.
- **Type a county's snow amount:** in Winter Studio, type an amount like 4.5 and click counties
  to set exactly that instead of picking a legend band.
- **Calendar date badge:** add a calendar-page badge to any graphic (Graphics Studio > Add >
  Date badge) so viewers know which day it's for: today, tomorrow, a few days out, a weekday or a
  date, with an optional "Made Sat 1:01 PM" line. Settings > Branding can also show when every
  full-screen graphic was made.
- **Models open instantly:** the app now loads the GFS, HRRR and NBM forecast models for your
  area in the background after start-up and keeps them up to date, so opening a model no longer
  means waiting. A new **Reload model data** button in Map Studio's model timeline gets fresh
  data right away, and Settings > Weather can turn background loading off.
- **Smoother and steadier:** model downloads, video exports and the maps now run in the
  background without slowing Program, and the app recovers on its own if one of them stops
  responding.
- **Live tab** (Ctrl+8): Go Live and Record with their status, every destination, output size
  and video quality, stream music, the presenter webcam, 24/7 mode and OBS, all in one place.
- **Show tab ribbon:** Run, Scene, Outputs, Captions, Schedule and Automation tabs; TAKE, Live
  map, Standby, Black and 24/7 in Run; only the chosen tab's panel under the preview; one
  transport row; a scene strip that opens up with scene names when the pointer is over it.
- **Hold map until Take** (optional, off by default): map edits wait off air until Send map to
  air, which puts them on Program with a dissolve.
- **Soft cuts:** cuts to air become a short dissolve (show scenes set to Cut still cut).
- **Standby slide** (optional): a title card on Program until the next take, from the Show tab
  or when the app opens.
- **Go Live to several platforms at once:** add YouTube, Facebook, Twitch, Kick, X, LinkedIn,
  Trovo, Rumble or any RTMP / RTMPS server (paste the server and key, like in OBS) and switch
  each on or off. Extra platforms use more upload speed but no extra computer power. Each one
  shows Live / Reconnecting / Failed, reconnects on its own, and one failing never stops the
  others. Stream keys are stored securely and never shown again. Your existing Go Live settings
  become the first destination automatically.
- **Faster streaming and recording (Windows):** Go Live and recordings use your graphics card
  (NVIDIA, Intel or AMD) when it can, which leaves more power for the rest of the app.
- **Output size, up to 4K:** 720p, 1080p, 1440p, 4K or a custom size for the Program window, Go
  Live and recordings. The Program window opens with its picture at exactly that size (press S
  to fit it again), so window capture in OBS gets every pixel.
- **24/7 mode** (Show tab): loops the show unattended; warnings break in and the show carries on
  after; a show that stops starts again, and a Go Live stream that drops is started again. Never
  turns on by itself.
- **The crawl with no alerts:** in 24/7 mode (or always, if turned on) the crawl takes turns
  showing the regional forecast and current conditions, with the station logo or a custom label
  in place of "WEATHER ALERTS". Sponsors keep rotating; an alert takes over at once.
- **Presenter webcam (Windows):** a camera box in a corner of Program, the stream and
  recordings: camera, corner, size and rounded / square / circle. Off by default.
- **Rain, snow or mix with a chance:** town plates read "RAIN 40%" from the National Weather
  Service's hourly chance of precipitation for each town.
- **Quick actions:** a row of buttons at the top of the map's right-click menu and the Map Studio
  side panel: clear the warning call-out, clear drawings, clear all storm tracks, refresh radar,
  and center here (menu) or reset the map (panel). The right-click menu also has Zoom in here,
  Copy coordinates and Reset map.

### Fixed

- **The app now starts on every Windows PC:** on some computers OpenWX wouldn't open and showed
  "VCRUNTIME140.dll was not found". Everything the app needs is now included, so there's nothing
  extra to install.

- **Model loops show the date:** the on-air time box on a model or forecast map now always shows
  the day and date ("Fri Dec 12 7:00 PM"), and so do comparison-panel headers. Before, loops up to
  7 days showed only the weekday, so a 2- or 3-day loop repeated the same weekday and time and
  viewers couldn't tell which point they were seeing.
- **Window positions are remembered correctly:** the studio and the Program window no longer
  overwrite each other's saved positions.

- **Call-outs are easy to read on every warning colour:** the small Type / Until box is now a
  dark box trimmed in the warning's colour, and titles always use readable text.
- **Website connection:** the optional website connection stays off until you enter your own
  address.
- **Linux AppImage is back:** the Linux AppImage download is available again.
- **Radar loads right away:** radar no longer waits for slower weather feeds, at start-up or on
  refresh. Before, it could take up to 40 seconds to show.
- **Old storm tracks clean themselves up:** a storm track leaves the map when its warning ends
  or after 3 hours without an update, so old tracks no longer come back when the app opens.
- **Reset map** (was "Clear map") keeps the show going: it clears drawings, storm tracks and extra
  layers only; the alert crawl and other overlay graphics, the sponsor and conditions boxes and
  where you dragged the on-air items stay.

## v0.1.5 build 120820261 · December 8, 2026 · alpha

### New

- **Warning call-outs, TV style:** clicking a warning titles the map with it ("TORNADO WARNING"
  in the warning's colour) and points a small Type / Until box (with time left, threat and areas)
  at the polygon with an arrow, placed clear of the polygon, the title and the crawl. The lower
  third no longer pops up on its own, so it doesn't sit on the crawl: Show lower third / Hide
  lower third in the Severe Weather Center adds it for that call-out, and "Always add the
  warning's lower third" brings back the old way. The large card is still there (turn off "Small
  Type / Until box").
- **Right-click menu on the map:** right-click to see everything under the pointer (storm cells
  and their path wedges, storm track cones, each alert, most dangerous first) and pick one. Only
  picking an alert calls it out on air; a storm or cone just opens its card.
- **Storm cell card and storm tracks:** clicking a storm cell or its path wedge shows that storm
  (strength, hail, lightning, motion, towns in its path with arrival times) with "Track this
  storm". Storm track cones are rounded, widen with distance and have dashed time bands with
  arrival times beside the cone; their card has "Remove this track", and tracking the same storm
  again replaces its cone. Cones made from a warning follow the warning's latest motion when it
  is updated or reissued.
- **Live alert cut-in:** while you're live, a new warning or watch in your coverage area cuts
  the stream to its full-screen alert graphic for 10-30 seconds, then goes back. Settings >
  Integrations > Go Live.
- **Go Live stream music:** play a music folder under the stream (volume, shuffle), in Settings
  and on the On-Air tab.
- **Crawl sponsor:** the alert crawl's label box now and then becomes a "BROUGHT TO YOU BY" card
  with the sponsor's logo; a new alert always wins. Settings > Branding & sponsors.
- **Current conditions box** on the map (On-Air tab) and an AM/PM clock.
- **Mesoscale discussions in the Severe Weather Center:** active SPC discussions at a glance
  (areas, concerning, watch chance, valid time, summary, full text), the ones touching your
  coverage area first and highlighted, with Show on map and Open at SPC.
- **FUTURE RADAR** label on nowcast and model radar frames, so a forecast frame is never taken
  for the current radar.
- **Hatched significant-severe areas:** tornado, wind and hail risk maps now hatch the areas the
  SPC marks for higher-end storms, with a small key. Settings > Weather turns it off. These are
  read straight from the SPC, including its new Conditional Intensity Groups (CIG 1-3: denser
  hatching for group 2, cross-hatching for group 3).
- **Go Live without OBS:** a GO LIVE button in the title bar streams Program straight to
  Facebook Live (or any RTMP/RTMPS server such as YouTube) with your stream key from Settings >
  Integrations > Go Live. Picture only: a silent audio track is sent, never your microphone or
  computer sound. The key is never written to logs or messages.
- **Scheduled and automatic Go Live:** set a start time (and optional length) for a stream that
  starts by itself, and/or go live with the radar when severe weather starts (Severe Mode, or a
  tornado or severe thunderstorm warning in your coverage area), ending by itself once it has
  been quiet for 5 to 60 minutes. All off by default.
- **Quick-take bar:** a thin strip under the title bar on every tab shows what is on air, a MAP
  TO AIR button and your last five graphics aired, each one click from air. Ctrl+M puts the map
  on air, Alt+1 to Alt+5 retake those graphics, F8 shows or hides the bar.
- **Brand kit:** Media > Brand kit imports your logos and colours from a .zip or a folder.
  Graphics show your logo in place of the station name (the horizontal logo in wide boxes, the
  stacked one elsewhere), blocks behind it take the kit's dark colour, and any graphic layer can
  use a kit colour as `$kit.<name>`. The app's own look doesn't change.
- **Name your risk days:** Settings > Branding has a "Name for a day with a severe weather risk"
  field (for example Weather Aware Day). The risk-day graphics use it in their titles.
- **More catalog graphics** (from CrowdedWX build 120520261): more SPC and long-range outlook
  layouts, a county risk map that fills each county with its SPC category, rain, snow and
  viewer report maps, hail size and rotation track maps, and reference cards.

### Fixed

- **Highest threat wins:** where alerts overlap, the more dangerous one is drawn on top (a Flood
  Watch no longer sits over a Severe Thunderstorm Watch), drawn once per threat level so the map
  stays smooth with many alerts up.
- **Warning call-out card** wraps its counties (whole names, "+N more") and grows to fit.
- **Dragging the time box, legend or clock** with a lower third or crawl up grabs them where they
  are drawn; the legend hides under a full lower third.
- **A feed host that stops answering** is skipped for 5 minutes after 3 failures, with one log
  line instead of a flood of errors.
- **Faster catalog:** the Graphics library sorts the catalog once instead of on every redraw, so
  scrolling and switching groups no longer stall for 2 to 4 seconds.
- **Typing in the graphics editor is instant again:** selecting or deleting text in a graphic
  could take up to a minute, because the editor's side panel rebuilt the whole template catalog
  on every keystroke. Its template list now shows search matches only.
- **Storm timing on severe graphics** describes the day the graphic shows and no longer says "no
  thunderstorms expected" while the SPC has a risk at home.
- **Smoother and lighter:** the app no longer freezes for seconds at a time in the Graphics
  library, studios without live video stop redrawing on every frame, and the graphics preview and
  library use less memory.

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
