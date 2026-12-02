# Lumen File Explorer — Native Windows build

This branch replaces the egui/eframe interface with native Win32 controls. It is Windows-only and uses the Windows common-controls ListView, native edit fields, push buttons, popup menus, and standard Windows window chrome.

## Current native UI pass
- Native Windows window and common-controls ListView in Details mode
- Native address and search fields
- Sidebar shortcuts for Home, Desktop, Downloads, Documents, Pictures, and This PC
- Back, Forward, Up, Refresh, Go, New Folder, Copy, Cut, Paste, Delete to Recycle Bin, Properties, and Terminal actions
- Native right-click menu
- Async folder scanning and background copy/move worker
- Sortable listing logic (name, size, date, type is wired internally; UI sort selector is a follow-up)
- Embedded multi-resolution blue folder icon for the executable and desktop shortcuts
- List view uses native Windows rendering rather than a custom immediate-mode UI

## Build
Requires Windows 10/11, Rust MSVC toolchain, and Visual Studio C++ Build Tools including the Windows SDK/resource compiler.

```cmd
cargo build --release
```

Run:

```cmd
target\release\lumen-file-explorer.exe
```

## Important scope notes
This is the first native Win32 migration pass, not a finished Explorer replacement. Rename currently reports that its native prompt is pending; the next pass should add a proper rename/create dialog, native shell drag/drop, multi-select, thumbnails, drive capacity display, tabs, ZIP support, transfer queue controls, and full clipboard interoperability. The current copy/cut/paste path uses Lumen's background transfer worker and the app's internal selection clipboard; it is not yet the full Windows shell clipboard format.


## Native Windows build fixes

This package includes compatibility fixes for windows-sys 0.61: Win32 menu handles are represented as pointer handles, EDIT control styles are cast to the correct width, and the user32 functions used by the prompt/window lifecycle are explicitly linked. Unused dependencies from the earlier UI prototype have been removed.


## Project Nova UI refresh (0.3.0)

This update refreshes the native Win32 interface with a light, structured Explorer-style layout:

- Navigation toolbar and integrated search field, plus clickable path breadcrumb segments. The address field remains available for direct path entry.
- Grouped left navigation for Quick Access, local drives, cloud-service placeholders (clearly marked not connected), and future tag filters.
- Details table ordered Name, Date Modified, Type, and Size, with multi-selection enabled by the native list view and a footer showing item count, selected count, and total file size.
- Right-side inspector showing the selected item's name, type, modified time, size, and parent location. A real thumbnail renderer is not included yet; the preview area currently identifies the selected item type.
- Existing embedded Lumen icon and standard Windows minimize, maximize, and close controls are retained.

Cloud connections, tag filtering, preview thumbnails, and interactive font/layout/extension settings are visual placeholders and are not connected to services or settings in this version.
