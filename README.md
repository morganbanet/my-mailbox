# My Mailbox

A cosy Gmail client for Windows and Ubuntu that treats your mail like real post: letters arrive in envelopes, you
break the wax seal to open them, and a little courier flies onto your desktop when something new comes in.

It's built with [Tauri](https://tauri.app), so it's small (a ~3.5 MB installer) and uses the web view
that's already part of the system (WebView2 on Windows, WebKitGTK on Linux).

![The inbox in the café theme](docs/screenshots/inbox-cafe.png)

## Features

- **Three looks:** café (airmail stripes and coffee tones), rustic (warm leather and paper) and fantasy
  (parchment, iron and wax).
- **A courier for new mail:** a robin, an eagle or a dragon flies in and waits on your taskbar with the
  letter. Click it to open the letter, or right-click to send it away. Choose **None** to turn
  notifications off completely.
- **Your mail on your PC:** letters from the period you choose (1 month to forever) are saved to this
  computer, so they open instantly and you can read them offline. Older letters stay in your lists and
  are fetched from Gmail when you open them. **Always keep on this PC** saves any single letter for good.
- **Your choice of folder:** keep your letters on this PC or on an external drive.
- **Backups:** export everything as a single `.zip` and import it on another PC.
- **Optional password:** seal your saved letters with a password (Argon2id + XChaCha20-Poly1305). The
  Choose when it locks: when the app starts, when it's minimized, when it's closed to the tray,
  after 5 to 25 minutes idle, or any mix of these.
- **Writing letters:** lined stationery, attachments, reply, reply to everyone, forward, and a
  seal-and-send animation.
- **Safe viewing:** pictures from senders stay hidden until you ask for them (so senders can't track
  you), risky attachments are flagged, and PDFs, images and Office files open in a built-in viewer.
- **Several Gmail accounts,** search with `from:`, `subject:` and `has:attachment`, page-by-page
  browsing of big folders, starring (synced with Gmail), filing away, sound effects, and starting with
  Windows.

| Fantasy | Rustic |
| --- | --- |
| ![Fantasy theme](docs/screenshots/inbox-fantasy.png) | ![Rustic theme](docs/screenshots/inbox-rustic.png) |

| Writing a letter | Settings |
| --- | --- |
| ![Writing a letter](docs/screenshots/compose.png) | ![Settings](docs/screenshots/settings.png) |

![The courier waiting on the taskbar with a new letter](docs/screenshots/courier.png)

*Screenshots use the built-in demo mailbox; all names and addresses are made up.*

## Install

Everything is on the [latest release](../../releases/latest) page.

**Windows:** download `My-Mailbox_x.y.z_x64-setup.exe` and run it. It installs for your user only, so
it doesn't need admin rights.

**Ubuntu** (22.04 or newer; other Debian-based systems too): download `My-Mailbox_x.y.z_amd64.deb`
and install it:

```sh
sudo apt install ./My-Mailbox_0.1.5_amd64.deb
```

Then open My Mailbox from your apps. **Other Linux systems:** download `My-Mailbox_x.y.z_amd64.AppImage`,
make it executable (`chmod +x My-Mailbox_*.AppImage`) and run it.

On Linux the mail window runs natively on Wayland. The courier flies in a see-through window over your
desktop, which Wayland doesn't let apps do, so the bird flies from a small helper that uses XWayland
(always there on Ubuntu). The tray icon needs a desktop that shows tray icons: Ubuntu does out of the box.

To sign in you need a Gmail **app password**, not your normal password:

1. Turn on 2-Step Verification for your Google account.
2. Create an app password at <https://myaccount.google.com/apppasswords>.
3. Enter your address and that app password in My Mailbox.

The app password is stored in Windows Credential Manager (on Linux, your system keyring through the
Secret Service, such as GNOME Keyring), never in a file.

## Build from source

You need [Node.js](https://nodejs.org), [Rust](https://rustup.rs) and the
[Tauri prerequisites for Windows](https://tauri.app/start/prerequisites/).

```powershell
npm install
npm run dev      # run it
npm run build    # make the installer in src-tauri\target\release\bundle\nsis
```

The Linux packages are built in Docker (Ubuntu 22.04, so they also run on newer releases). From
Windows, or anywhere Docker runs:

```powershell
linux\build-linux.ps1    # the .deb and AppImage land in linux\out
```

The interface is plain HTML, CSS and JavaScript in `ui/`. To work on it in a browser with a made-up
mailbox, serve that folder and open `index.html?office`:

```powershell
python -m http.server 5179 --directory ui
```

## How it's put together

| Folder | What's inside |
| --- | --- |
| `ui/` | The interface: `app.js` (the mailbox), `send.js` (the seal-and-send scene), `bird.js` (the desktop courier), `bird-art.js` (courier drawings), `sound.js` (synthesized sound effects), themes |
| `src-tauri/src/` | Rust: `gmail.rs` (IMAP and SMTP), `mailbox.rs` (keeping the copy in step), `local.rs` (the SQLite index and saved letters), `vault.rs` (password sealing), `main.rs` (windows, tray and commands) |
| `design/` | Source artwork for the icons and wax seal |
