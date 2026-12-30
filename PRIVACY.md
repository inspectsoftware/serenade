# Privacy

Serenade collects nothing. There is no telemetry, no analytics and no account with us. Nothing you do in the app is sent to its makers.

## Who your PC talks to

Serenade's network code refuses every host that is not on the list in [`hosts.rs`](crates/serenade-net/src/hosts.rs).

| Host | When |
|---|---|
| `music.youtube.com`, `www.youtube.com`, `*.googlevideo.com`, `*.ytimg.com`, `*.ggpht.com`, `*.googleusercontent.com` | Always: this is where the music, the catalogue and the covers come from |
| `s.youtube.com` | Signed in: adds a play to your YouTube history, unless "Remember played songs" is off |
| `accounts.youtube.com` | Signed in: keeps the session alive |
| `lrclib.net` | Only if you turn on LRCLIB lyrics. It gets the title, artist, album and length of a song whose lyrics you open, or the words you search for |
| `sponsor.ajay.app` | Only if you turn on "Skip parts without music", and only for music videos. It gets the first five characters of a hash of the video's address, which many videos share, so it does not learn which one you play |
| `ws.audioscrobbler.com`, `api.listenbrainz.org` | Only if you connect Last.fm or ListenBrainz. They get the title, artist, album and length of a song when it starts, again with the time once you have heard half of it or four minutes, and when you like it. ListenBrainz also gets the song's address |
| `raw.githubusercontent.com` | Once a day, and when nothing plays any more: asks for a file with fixes, unless "Fetch fixes when YouTube changes" is off |
| `github.com`, `release-assets.githubusercontent.com`, `objects.githubusercontent.com` | Once a day: asks which version is the newest, and downloads it, unless "Update automatically" is off. A portable copy only asks and downloads nothing |

A search asks YouTube Music and, for videos that YouTube Music does not have, `www.youtube.com`. So does "Watch the music video" when YouTube Music has none. `www.youtube.com` is always searched without your account.

These services see your IP address, as they do when you open their websites. Google's own privacy policy applies to everything on YouTube.

On the first start, Serenade contacts nobody until you choose "Sign in" or "Continue without account".

## What stays on your PC

Serenade keeps these in `%LOCALAPPDATA%\Serenade` and `%APPDATA%\Serenade`, and nowhere else:

- your settings and theme files; the settings name the songs and artists you never want to hear and the shelves you hid
- the queue, the volume, the last 50 searches and the last Home page
- the lyrics you opened, and the lyrics and times you chose yourself
- songs you like and play without an account; they are not copied to an account later
- the videos in "Saved from YouTube"
- covers, and songs you played or downloaded, encrypted for your Windows account
- which songs, albums, playlists and episodes you downloaded
- for each account: its name and picture, the session cookies, encrypted for your Windows account, the pages of its library, and changes that YouTube has not received yet
- for Last.fm and ListenBrainz: your name there and the sign-in, encrypted for your Windows account, and up to 5,000 songs you heard while they could not be reached, for at most 14 days
- a log of limited size, without song names, links or cookies
- the installer of an update, until the next start after it
- up to ten crash reports, see [below](#crash-reports)

"Start with Windows" adds one entry to the list of startup apps in the registry, and turning it off removes it.

Removing an account in Settings deletes what belongs to it. Its downloads stay only if you choose so. The uninstaller removes the entry for "Start with Windows" and asks whether these folders should go too; it keeps them unless you say so.

The portable copy keeps all of this in the folder `data` beside the program instead.

## What Windows shows

Serenade tells Windows the title, artist, album and cover of the song that plays, for media keys, the volume flyout and the lock screen. Other programs on your PC can read this, as with every music player. The icon next to the clock and the name of the window, which Windows shows above the taskbar, name the song as well, but not in private mode.

A second start of Serenade hands its link over to the first one. Only programs of your own Windows account can use this way, and nothing of it leaves your PC.

## Discord, Last.fm, ListenBrainz and other programs

All of these are off until you turn them on in Settings, under "Connections". Serenade asks once about the status on Discord, on the first start or in a notice. None of them hears anything in private mode.

- **Discord:** Serenade tells the Discord app on your PC which song or music video plays, and Discord shows it to others by its own rules. You choose whether the artist, the cover, the time, a link to the song and a "Try Serenade" button are part of it. Discord loads the cover and the artist's picture from Google's servers. For the picture, Serenade asks YouTube Music for the artist's page once. The status disappears when the music pauses or Serenade closes.
- **Last.fm and ListenBrainz:** these websites keep what you hear and like. ListenBrainz profiles are public. "Disconnect" deletes the sign-in and everything that still waits to be sent from your PC. What the websites already have stays there until you delete it there.
- **Local connection:** programs on your PC that know its token can see what plays and control it. It can't be reached from other devices, and websites are refused. See [docs/local-connection.md](docs/local-connection.md).

## Private mode

In private mode Serenade adds nothing to your YouTube history, and it writes nothing to this PC that names a song: no played songs, searches, likes, lyrics, queue, covers or cached songs. Discord, Last.fm, ListenBrainz and programs that use the local connection learn nothing about it either. Searches go out without your account, and the browser window keeps nothing. It stays on until you turn it off, also after a restart.

What you play, search and like in private mode is held in memory and is gone when you turn private mode off or close Serenade. The queue from before then comes back at the next start. If you are signed in, likes and changes to your library still go to your account.

Three things stay because you ask for them: what you download, what you put on the "Never play" list, and shelves you hide.

## Crash reports

When something in Serenade crashes, it writes a text file to `%LOCALAPPDATA%\Serenade\crashes`. It holds the version of Serenade and Windows, where in the program the crash happened, your settings and the last 100 lines of the log. Names in the settings, songs, addresses, cookies, tokens, e-mail addresses and your Windows user name are left out. There is no copy of the memory.

Nothing sends this file. After a crash Serenade offers to show it to you. If you press "Open an issue on GitHub" there, your browser opens GitHub with the text filled in, and only you can submit it.

## The browser window

Signing in, the backup player and music videos use Microsoft's WebView2, the browser part of Windows, in a separate program called `serenade-web.exe`. It opens the pages of Google and YouTube, and of your company if your account signs in there. Serenade tells WebView2 not to send crash dumps to Microsoft. WebView2's required diagnostic data can't be turned off by an app.

The backup player starts only when Serenade can't get a song directly, and YouTube's video player only when you open a video. Then YouTube's own page runs as it would in a browser: it shows ads and does its own measuring, and Serenade's host list does not apply to it. YouTube may ask about cookies first. Serenade shows you that question and does not answer it for you.

The page's cookies and your answer stay in `%LOCALAPPDATA%\Serenade\web\guest`. That profile knows nothing about your account. Delete the folder to be asked again.

The browser profile used for signing in is deleted when the window closes. When the backup player needs your account, it gets the session cookies in a profile of its own, which is deleted when it ends. In private mode, or with "Remember played songs" off, it never gets them.

## Your sign-in

Serenade never sees your password: you type it into Google's own page. It keeps the session cookies that the page leaves behind and sends them only to `music.youtube.com`, `www.youtube.com`, `s.youtube.com` and `accounts.youtube.com`. "Sign in another way" takes the same cookies from a request you copy out of your own browser.
