---
bump: minor
floor: minor
---
- The views are now tabs in a nav bar with the Merlit logo, the same in `merlit app` and in the browser.
- New side bar, at the left of every view: All papers, Recently added (the last 30 days), Not in a collection, and your Collections as a tree with their paper counts. It can be collapsed, and Settings can hide its fixed entries.
- Collections: group papers under a name and put Collections inside others. Create, rename, move and delete them in the side bar. Add papers by drag, from the right-click menu, from the paper view, or several at once with the tick boxes. Deleting a Collection never deletes a paper.
- Smart collections: save the Library's filters under a name, and the Collection always shows the papers that match. "Edit filters" changes them later.
- The Library's filters and the full-text search cover only the open Collection.
- Collections are saved in `collections.toml` in the Data root, so they follow it to your other machines. `merlit check` reports mistakes in that file, and renaming a tag or an author updates the Smart collections that use it.
- `merlit mcp`: agents can list, open, create and rename Collections, and add or remove papers. Deleting one (`confirm_collection_remove`) needs your click in the Dashboard.
- A click on a tag or an author now asks first when it would drop unsaved input.
