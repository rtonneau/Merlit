---
bump: minor
floor: minor
---
- Dashboard Settings: Test connection also tests OpenAlex and says whether the API key is set and accepted, with its daily budget (`python tools/base/openalex.py test` from the CLI).
- Dashboard Add papers: each row of Loose papers and Supplements has a bin icon that moves the PDF to the Recycle Bin; uploads never converted are moved there automatically after 30 days (PDFs copied in by hand are kept).
- Dashboard Library: the Library button now clears every filter (tag, author, topic, year, text) as well as closing an open paper.
