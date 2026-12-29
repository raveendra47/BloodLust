# BloodLust Browser Extension Privacy Policy

The BloodLust browser extension does not collect, store remotely, sell, or transmit any personal
data, browsing history, analytics, or telemetry to any external server.

## What data the extension accesses locally

- **Download URLs, filenames, referrers, and site cookies:** When you start a download or send a
  link or media stream via the extension, the extension reads only the cookies belonging to that
  specific target URL and sends the request directly to the BloodLust desktop application listening
  on `http://127.0.0.1` on your own computer, authenticated with the pairing key you enter.
- **Extension settings:** Your pairing key, port, file-size threshold, file-ending filters,
  excluded sites, and modifier key are stored strictly locally in your browser's
  `storage.local` area.
- **Detected page media:** Video, audio, and HLS stream URLs detected in an open tab are kept in
  ephemeral `storage.session` memory only until the tab navigates away or closes.
- **Private / Incognito windows:** Downloads started in private windows are never intercepted or
  sent to BloodLust.