# Safety

What Downspout does so that a download cannot harm you, and what it cannot do.

## Files

- A download is written to `<name>.part`. It gets its name only when every byte is there and the SHA-256, if you gave one, is right.
- A finished file never replaces another one. The second `film.mp4` becomes `film (1).mp4`.
- The name comes from the server, so it is cleaned: no folders, no control characters, no names that Windows reserves.
- Parts are only joined when the server says that they belong to the same version of the file.
- Finished files are marked as downloaded, so macOS and Windows warn before they open a program.
- Removing a download keeps a finished file. If you choose to delete it too, it goes to the trash.

## Logins

- Cookies and passwords in an address stay in memory. They are never written to the list, and they are gone when the app closes. A download that needs them may then have to be started again from the browser.
- They are only sent to the server that they are for. A redirect from https to http is refused.

## The browser

- The extension reaches the app through native messaging, which only starts for this one extension. No port is open that a web page could reach.
- The app takes addresses that begin with http or https, and nothing else.
- To send every download to the app, the extension needs access to all sites, their cookies, the list of downloads and the addresses of tabs. It sends nothing anywhere but to the app. Its code is short and in `extension/`.
- Private windows are left alone, because the list of the app would be a trace.

## What it cannot do

- It does not look for viruses. Mark and warning of the system are all there is.
- It does not wait for the disk when a file is finished, as browsers do not. If the power goes in the seconds after, a file can be marked as finished and not be whole.
- Without a SHA-256 from a place you trust, nobody can say that a server sent the right file.
- The list of downloads is a file that only your user can read. It is not encrypted.
