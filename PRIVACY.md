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
| `sponsor.ajay.app` | Only if you turn on SponsorBlock |
| `ws.audioscrobbler.com`, `api.listenbrainz.org` | Only if you connect Last.fm or ListenBrainz |
| `raw.githubusercontent.com`, `github.com`, `release-assets.githubusercontent.com`, `objects.githubusercontent.com` | Fixes and updates, each with its own switch |

These services see your IP address, as they do when you open their websites. Google's own privacy policy applies to everything on YouTube.

On the first start, Serenade contacts nobody until you choose "Sign in" or "Continue without account".

## What stays on your PC

Serenade keeps these in `%LOCALAPPDATA%\Serenade` and `%APPDATA%\Serenade`, and nowhere else:

- your settings and theme files
- the queue, the volume, the last 50 searches and the last Home page
- the lyrics you opened, and the lyrics and times you chose yourself
- songs you like and play without an account; they are not copied to an account later
- covers, and songs you played or downloaded, encrypted for your Windows account
- which songs, albums, playlists and episodes you downloaded
- for each account: its name and picture, the session cookies, encrypted for your Windows account, the pages of its library, and changes that YouTube has not received yet
- a log of limited size, without song names, links or cookies

Removing an account in Settings deletes what belongs to it. Its downloads stay only if you choose so. Delete both folders to remove everything.

## Private mode

In private mode Serenade adds nothing to your YouTube history, to the played songs on this PC or to your last searches. Searches go out without your account, and the browser window keeps nothing. It stays on until you turn it off. What you download in private mode stays until you remove it.

Serenade is still being built: the queue and the encrypted song cache are kept in private mode too, until that part is done.

## The browser window

Signing in, the backup player and music videos use Microsoft's WebView2, the browser part of Windows, in a separate program called `serenade-web.exe`. It opens the pages of Google and YouTube, and of your company if your account signs in there. Serenade tells WebView2 not to send crash dumps to Microsoft. WebView2's required diagnostic data can't be turned off by an app.

The backup player starts only when Serenade can't get a song directly, and the video window only when you open a video. Then YouTube's own page runs as it would in a browser: it shows ads and does its own measuring, and Serenade's host list does not apply to it. YouTube may ask about cookies first. Serenade shows you that question and does not answer it for you.

The page's cookies and your answer stay in `%LOCALAPPDATA%\Serenade\web\guest`. That profile knows nothing about your account. Delete the folder to be asked again.

The browser profile used for signing in is deleted when the window closes. When the backup player needs your account, it gets the session cookies in a profile of its own, which is deleted when it ends. In private mode, or with "Remember played songs" off, it never gets them.

## Your sign-in

Serenade never sees your password: you type it into Google's own page. It keeps the session cookies that the page leaves behind and sends them only to `music.youtube.com`, `www.youtube.com`, `s.youtube.com` and `accounts.youtube.com`. "Sign in another way" takes the same cookies from a request you copy out of your own browser.
