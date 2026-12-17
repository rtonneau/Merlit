---
bump: minor
floor: minor
---
- Cite in Word (Windows, Microsoft 365): a Merlit pane in Word finds your papers and references, inserts citations in the text and in footnotes, and writes the bibliography. Turn it on in Settings or with `merlit word enable`; `merlit word disable` removes everything. See "Cite in Word" in `docs/INSTALL.md`.
- Insert beside a work found cites it in one click. Works inserted right beside a citation go into it, each once, and the IEEE style writes them in one pair of brackets, with ranges: `[1, 3, 4]`, `[1–5]`. Update joins citations that already stand side by side.
- Update renumbers the citations and rewrites the bibliography after you moved or deleted text. A citation you changed by hand is never overwritten without asking.
- Ten citation styles come with Merlit (Vancouver, IEEE, APA, Chicago, Harvard, two of Elsevier, Nature, ACS, Springer), and you can add your own CSL files. Each document keeps its style.
- Documents carry the details of the works they cite: co-authors without Merlit read and print them as they are.
- EndNote documents can be converted: after a preview, a converted copy opens and the original stays unchanged.
- New References view for the works you cite without having their paper: add them by DOI, by title, by hand, or from a BibTeX or RIS file. They are kept in `references.bib` in the Data root; when you add the paper itself, it takes over. `merlit check` reports mistakes in that file.
- "Open in Merlit" in the pane shows a cited work in the Merlit window.
- Because of a fault of Office since September 2026, Word forgets the Merlit button when it closes: pick Merlit under Home > Add-ins after each start of Word.
- `merlit doctor` checks the Word pane, and updates stop and restart its service (`merlit word stop` and `start`).
