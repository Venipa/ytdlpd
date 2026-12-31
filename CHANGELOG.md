## 1.3.0 - Unreleased

### New

- On macOS and Linux, an update now shows the same small window as on Windows, and says so when it could not be installed.
- Drop shelf on Windows: drag a link to a corner of the screen and a shelf comes out. Drop it on a format, or anywhere else on the shelf for your default. Switch it on in Settings, Drop shelf, where you also set its place, its look and what follows a drop.
- The shelf can offer links you copy too: click a format instead of dropping on it. This has its own switch on the same page, where you also choose one Ctrl+C or two, and a small tab or the whole shelf.
- Drag a link, or marked text with links in it, from the browser onto the window to add it.

### Fixed

- The download bar in the browser now shows on Reddit's video player.
- On X the bar also shows on portrait videos and in the video viewer, and no longer for a video behind an open picture.
- When GitHub takes no more requests from your network, the update check says until when and checks again by itself.
- A copied link inside Markdown text, such as `[Video](https://...)`, is found.
- The time line of a notification runs smoothly instead of in steps.
- The sidebar scrolls when the window is too short for it. A failed update no longer pushes the tools out of the window.

## 1.2.1 - 2026-12-31

### New

- Download videos that need your sign-in, straight from the browser extension. The cookies are used once and then forgotten.
- Portable version for Windows: unzip it, run it, everything stays in one folder.
- New installer for Windows: choose who it is for, the folder and a desktop icon. It updates the copy you have.
- Removing the app on Windows can delete your settings, history and cookies too, if you tick the box.
- The macOS download opens with a picture that shows where to drag the app.

### Fixed

- Info files written by yt-dlp no longer contain cookies.
- A crafted link can no longer start the app's updater or load code from another folder.
- On X, the browser extension offers the download on videos instead of pictures, also in the timeline.
- The browser extension has the same version number as the app. It always said 0.1.0 before.

## 1.1.1 - 2026-12-30

### Fixed

- The download bar no longer shows on logos, menus, channels and feeds.
- A channel's live page downloads as one video.
- Page details that can hold sign-in cookies are no longer stored, and old ones are deleted.
- Log lines no longer contain cookies.
