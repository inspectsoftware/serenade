## Places

home = Home
explore = Explore
charts = Charts
moods = Moods & genres
new-releases = New releases
settings = Settings
sidebar = Places
player = Player
back = Back
forward = Forward
nothing-before = No earlier page
nothing-after = No later page

## Search

search-placeholder = Search songs, albums and artists
suggestions = Suggestions
forget-search = Remove this search
play-link = Play the song from this link
open-link = Open this link
all = All
filter-songs = Songs
filter-videos = Videos
filter-albums = Albums
filter-artists = Artists
filter-playlists = Playlists
filter-podcasts = Podcasts
filter-episodes = Episodes
best-match = Best match
did-you-mean = Showing results for
nothing-found = Nothing found for “{ $text }”
nothing-found-hint = Check the spelling or try fewer words.
search-everything = Search everything
broken-song-link = This link has no valid song in it. Copy it again from YouTube.
broken-playlist-link = This link has no valid playlist in it. Copy it again from YouTube.
broken-page-link = This link has no valid page in it. Copy it again from YouTube.
unknown-link = This kind of YouTube link cannot be opened here.
cannot-open-link = The link could not be opened. { $why }

## Pages

play = Play
shuffle = Shuffle
radio = Radio
more = More
show-more = Show more
show-less = Show less
show-all = Show all
scroll-back = Scroll back
scroll-forward = Scroll forward
no-more-this-way = Nothing more this way
compact-list = Compact list
whole-world = Worldwide
explicit = Explicit
kind-album = Album
kind-artist = Artist
kind-playlist = Playlist
kind-podcast = Podcast
column-title = Title
column-artist = Artist
column-album = Album
column-plays = Plays
column-length = Length
loading = Loading…
loading-all = Loading all songs to sort them: { $count } so far
nothing-here = Nothing here
nothing-here-hint = YouTube Music shows nothing on this page right now.
page-offline = No connection
page-slow-down = YouTube asked to slow down
page-changed = YouTube changed this page
page-not-found = This page does not exist
page-needs-account = This page needs an account
page-failed = This page could not be loaded
shows-older-page = This is the last saved page. { $why }
try-again = Try again
details = Details
open-in-browser = Open in browser

## Menus

open-page = Open
play-next = Play next
add-to-queue = Add to queue
start-radio = Start radio
remove-from-queue = Remove from queue
go-to = Go to { $name }
copy-link = Copy link
link-copied = Link copied

## Player

pause = Pause
previous = Previous
next = Next
repeat-off = Repeat: off
repeat-all = Repeat: all songs
repeat-one = Repeat: this song
seek = Position in the song
time-of = { $at } of { $length }
volume = Volume
mute = Mute
sound-on = Sound on
now-playing = Now playing: { $title }
nothing-playing = Nothing is playing
reconnecting = Waiting…
no-sound-device = No sound device
sound-device-gone = Sound device unplugged
sound-device-busy = Another app uses the sound device alone
sound-device-failed = The sound device does not work
watch-video = Watch the music video
ad-plays = An ad plays before the song
ad-left = { $seconds ->
    [0] Ad
    [one] Ad, { $seconds } second left
   *[other] Ad, { $seconds } seconds left
}
backup-player = Backup player
backup-player-why = { $why } So YouTube’s own player plays this song, on the sound device chosen in Windows. The next songs play directly again as soon as that works.
official-after-refusal = YouTube refused to send this song directly.
official-after-change = YouTube changed how it sends songs, and Serenade looks for a fix.
official-after-waiting = YouTube took too long to send this song directly.
consent-title = Answer YouTube’s question and the music goes on - { $name }

## Queue

queue-title = Queue
songs = { $count ->
    [one] { $count } song
   *[other] { $count } songs
}
similar-songs = Similar songs
finding-similar = Finding similar songs…
clear-queue = Clear the queue
queue-is-empty = The queue is empty
queue-empty-hint = Play a song, or use “Add to queue” in its menu.
queue-cleared = Queue cleared
undo = Undo
close = Close
added-next = { $count ->
    [one] Plays next
   *[other] { $count } songs play next
}
added-last = { $count ->
    [one] Added to the queue
   *[other] { $count } songs added to the queue
}

## Lyrics and other views

lyrics = Lyrics
lyrics-from = From { $source }
lyrics-have-no-times = These lyrics have no times, so they do not move with the song.
lyrics-failed = The lyrics could not be loaded
instrumental = Instrumental
no-lyrics = No lyrics for this song
lrclib-offer = LRCLIB is a free, open lyrics site. It gets the song’s title, artist, album and length, and nothing about you.
lrclib-is-off = LRCLIB is switched off
use-lrclib = Use LRCLIB
search-lyrics = Search other lyrics
title-and-artist = Title and artist
search-failed = The search did not work
no-other-lyrics = No lyrics found
times-for-words = Timed word by word
times-for-lines = Timed line by line
no-times = Without times
lyrics-sooner = Lyrics earlier (with Shift: half a second)
lyrics-later = Lyrics later (with Shift: half a second)
in-time = In time
automatic-lyrics = Back to the automatic lyrics
now-playing-title = Now playing
open-now-playing = Show cover and lyrics large
back-to-pages = Back to the pages
mini-player = Mini player
stay-on-top = Stay on top of other windows
back-to-window = Back to the large window
mini-cannot-open = The mini player could not open.

## First start

welcome = Welcome to { $name }
welcome-what = It plays the music of YouTube Music. You need no account, and signing in comes with a later version.
welcome-terms = YouTube and Google did not make or approve this app. YouTube’s terms do not allow unofficial apps, so using it is your own choice and risk.
start-listening = Start listening

## Problems while playing

cannot-play = “{ $title }” cannot be played. { $why }
saved-song-damaged = The saved copy of “{ $title }” was damaged and is loaded again.
stopped-after-failures = Five songs in a row could not be played, so playback stopped.
nothing-left-to-play = No song in the queue can be played.
offline-while-playing = No connection. Playback goes on when it is back.
too-many-songs = Too many songs in a short time. Playback goes on in { $wait }.
cannot-keep-songs = Songs cannot be saved on this PC. Check the free space on the disk.
needs-webview = This needs WebView2 from Microsoft, which is not on this PC. Everything else works without it.
get-webview = Get it from Microsoft
asks-consent = YouTube asks about cookies. Answer in its window and the music goes on.
no-consent = “{ $title }” was skipped because YouTube’s question was closed. It is not asked again until the next start.
cannot-open-video = The video window could not open.
cannot-find-video = The music video could not be looked up. { $why }
has-no-video = “{ $title }” has no music video.
open-live = Open YouTube’s player
nothing-similar = No similar songs. { $why }
list-is-empty = This list has no songs.
cannot-open-list = The list could not be loaded. { $why }
player-cannot-start = The player could not start. The log in Settings, Privacy says why.
settings-were-broken = The settings file was not readable, so the usual settings are used. The old file is kept beside it.
database-was-damaged = The saved data was damaged. What could be read was brought back.

why-offline = Check the internet connection.
why-refused = YouTube refused to send it. Try again later.
why-changed = YouTube changed something. Serenade looks for a fix.
why-slow-down = Try again in { $wait }.
why-slow-down-a-while = Try again in a few minutes.
why-not-found = It was removed or the address is wrong.
why-needs-account = Signing in comes with a later version.
why-unknown = Try again. If it keeps failing, open it in the browser.
blocked-gone = It was removed or is private.
blocked-not-offered = It is not offered in your country.
blocked-age = It has an age limit and needs an account.
blocked-live = It is a live stream, which only YouTube’s player can play.

## Settings

search-settings = Search settings
no-such-setting = No setting with this name. Try another word.
open-folder = Open folder
clear = Clear
appearance = Appearance
theme = Theme
theme-hint = Light, dark or the same as Windows.
theme-system = Same as Windows
theme-light = Light
theme-dark = Dark
tint = Colour from the cover
tint-hint = How strongly the playing song’s cover colours the window.
theme-file = Theme file
theme-file-hint = Your own colours, font and corners.
theme-file-none = None
playback = Playback
quality = Sound quality
quality-hint = Automatic uses less data on a metered connection.
quality-auto = Automatic
quality-high = High
quality-normal = Normal
quality-low = Low
device = Sound device
device-hint = Where the music plays.
device-default = Same as Windows
device-missing = A device that is not connected
pause-on-unplug = Pause when headphones are unplugged
pause-on-unplug-hint = Otherwise the music goes on with the next device.
similar-at-end = Play similar songs at the end
similar-at-end-hint = When the queue ends, the music goes on with songs like the last one.
storage = Storage
cache-size = Saved songs
cache-size-hint = Played songs stay on this PC, so they start at once next time.
cache-used = { $used } MB in use. Played songs stay on this PC, so they start at once next time.
cache-off = Off
megabytes = { $count } MB
gigabytes = { $count } GB
past-searches = Past searches
past-searches-hint = The last 50 searches, kept only on this PC.
searches-cleared = Past searches cleared
privacy = Privacy
lrclib-lyrics = Lyrics from LRCLIB
lrclib-lyrics-hint = When YouTube has no lyrics that move with the song, this free site is asked. It gets the song’s title, artist, album and length.
fetch-fixes = Fetch fixes when YouTube changes
fetch-fixes-hint = A small signed file from GitHub, once a day. Nothing about you is sent.
log-files = Log files
log-files-hint = What went wrong, without song names or addresses. They stay on this PC.
about = About
about-hint = Free software under the GNU GPL 3.0. No telemetry.
source-code = Source code
