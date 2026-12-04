Pxna for Windows (portable)
===========================

Pxna is a self-hosted file manager. This package contains the daemon, the web
client, and ffmpeg 9. It does not need Rust, Node.js, Docker, or an installer.

Quick start
-----------
1. Unzip this folder anywhere you can write, for example Documents\Pxna.
2. Open pxna.toml in Notepad and set the path of the "contents" library to the
   folder you want to browse. Use forward slashes or double backslashes:
       path = "D:/Photos"
   The library is read-only by default. Set readonly = false only when you want
   Pxna to move, rename, or delete files.
3. Double-click start.bat.
4. Open http://127.0.0.1:6050/ in your browser and create the owner account.

To stop Pxna, press Ctrl+C in the console window.

Notes
-----
- Always start Pxna with start.bat. It changes the working directory so that
  the bundled ffmpeg is found.
- Windows SmartScreen may warn because the executable is not signed. Choose
  "More info" and "Run anyway" only if you downloaded this package from the
  official release page.
- The daemon is built with the Microsoft C++ toolchain. If Windows reports that
  VCRUNTIME140.dll or MSVCP140.dll is missing, install the Microsoft Visual C++
  Redistributable (x64):
  https://aka.ms/vs/17/release/vc_redist.x64.exe
- The state directory (state\) holds the database, thumbnails, and caches.
  Deleting it resets Pxna, including ratings, tags, and settings.
- HEIC/AVIF images that need an alpha channel are not supported in this build,
  because heif-dec is not bundled.
- This package is not a Windows service. Pxna runs while the console window is
  open.
- The web client is served at the same address. To use it from another device,
  change listen_addr in pxna.toml to 0.0.0.0:6050 and allow the port in Windows
  Firewall, or use a VPN such as Tailscale.

License
-------
Pxna is licensed under the GNU Affero General Public License v3.0. See LICENSE.
This package also contains FFmpeg. See THIRD_PARTY_NOTICES.txt and
ffmpeg\LICENSE.txt.
