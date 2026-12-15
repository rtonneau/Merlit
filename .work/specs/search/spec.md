# Search

## Purpose

Two searches find things in the base. Text search finds the words a reader types, in the cards, the paper texts and the notes. Semantic search finds the meaning, over vectors of the cards and of the passages of the texts that each machine keeps in its own cache, with a hybrid form that adds word matching, an optional reranking, and Related papers. The models and the weights are in the glossary and the ADRs. How agents and the Dashboard call the searches is in `agent-link` and `dashboard`.

## Requirements

### Requirement: Text search finds words in the base

The text index SHALL cover each paper's card, main text and supplement text, and the notes, and nothing else. A match SHALL ignore case, white space, markup and the way a symbol is written, and SHALL be shown with its original text around it, its file, its kind and its PDF page.

#### Scenario: Only cards, texts and notes are searched

- WHEN a query matches records, files under `not_to_use/` or other files too
- THEN hits come only from cards, `.lite.md` and `.si.lite.md` texts and `notes/*.md`

#### Scenario: Case, spacing and LaTeX are ignored

- WHEN the query is `2 µm`, `2µm` or `2 µ m of mylar` and the text says `2 \( \mu \) m of Mylar`
- THEN it is found once, and the snippet is the original text

#### Scenario: Match inside mathematics shows the whole span

- WHEN a match lies inside `$...$`
- THEN the matched text covers the whole mathematical spans it touches

#### Scenario: Page comes from the preceding marker

- WHEN a match follows a page marker
- THEN its page is that marker's, a supplement has its own pages, and a card or a note has none

#### Scenario: Markers and empty queries find nothing

- WHEN the query is `page 2`, or empty or blank
- THEN there is no hit

#### Scenario: Limit caps the hits, not the total

- WHEN `limit` is smaller than the number of matches
- THEN fewer hits are returned and the total still counts every match

### Requirement: The text index follows the files

The index SHALL be updated for a changed, new or removed file or folder without a restart, and SHALL ignore a change to a file it does not index.

#### Scenario: Changed file is re-read

- WHEN a text file changes
- THEN the new words are found and the old ones are not

#### Scenario: New and removed folders follow

- WHEN a paper folder is created, or removed, or the whole root is rescanned
- THEN its files are added or dropped, and the notes folder is read one level down

### Requirement: Texts are cut into what is embedded

Each paper SHALL give its card vectors, one from its title, summary and tags and one for each Key finding, and its passages, windows of words of a text that overlap by some words, never cross a page and carry no page marker.

#### Scenario: Card gives a head and one text per finding

- WHEN a card has a summary and Key findings
- THEN its texts are the head, then one for each finding, with its continuation lines, and nothing from the other sections

#### Scenario: Long page is cut into overlapping windows

- WHEN a page is longer than one window
- THEN windows follow one another with a shared overlap, the last one ends with the page's last word, and none is made only of overlap

#### Scenario: Passages never cross a page

- WHEN a text has several pages and a supplement
- THEN each passage keeps its page and its source, main or supplement, and holds no marker

### Requirement: The Vector cache keeps vectors incrementally

The Vector cache SHALL keep each machine's vectors in a database of the state folder, keyed by model and revision and by the hash of each text, and SHALL embed only what is new or changed.

#### Scenario: Second refresh embeds nothing

- WHEN the cache is refreshed twice with no change
- THEN the second embeds no text, and the cache holds what the first embedded

#### Scenario: Edited page embeds only that page

- WHEN one page of a text changes
- THEN only its passage is embedded again

#### Scenario: Edited card embeds only the card

- WHEN a card changes, or a Key finding is added
- THEN all the card's texts are embedded again and no passage is

#### Scenario: Removed paper or page is dropped

- WHEN a paper or a page disappears
- THEN its vectors are dropped without embedding anything

#### Scenario: Rebuild embeds everything

- WHEN a full rebuild is asked, as `merlit embed --full` does
- THEN every card and passage is embedded again

### Requirement: Semantic search ranks papers

Semantic search SHALL rank papers by merging two rankings, the papers by their card score and the papers by their best passage, drop hits too weakly similar, and list for each paper its best few passages with their page and source. Hybrid search SHALL merge in a third ranking by word match.

#### Scenario: Paper and best passages are found

- WHEN a query is about a paper's subject
- THEN that paper comes first, with at most three passages, best first, each with its page, source and similarity

#### Scenario: Weak hits are dropped

- WHEN a card or passage is barely similar to the query
- THEN it is not listed, a paper with nothing left is not listed, and a card without similarity keeps its passages

#### Scenario: Card score blends head and best finding

- WHEN a card has a head vector and finding vectors
- THEN its score is the head blended with the best finding, not the best vector alone, and a card with no finding scores by its head

#### Scenario: Hybrid brings back a word match

- WHEN a paper is invisible to the vectors but holds the query's rare word
- THEN hybrid search lists it, and a paper in all three rankings beats one in two

### Requirement: A cross-encoder can reorder the top papers

Reranking SHALL reorder the top papers of a semantic or hybrid ranking by merging their earlier rank with their rank by the best score of a cross-encoder over their passages and card text. It SHALL be on by default, SHALL be turned off by `--no-rerank`, and SHALL never apply to Related papers.

#### Scenario: Reranker reorders the top candidates

- WHEN a search is reranked
- THEN the top papers are reordered by the merge of the two ranks, each carries its rerank score, and the others follow in their earlier order

#### Scenario: Rerank is the default and can be turned off

- WHEN `merlit semantic` runs with and without `--no-rerank`
- THEN the result is marked reranked with rerank scores in the first case, and neither in the second

### Requirement: Related papers are the nearest cards

`merlit related KEY` SHALL list the papers whose card vectors are nearest to the paper's, comparing the renormalised mean of each paper's card vectors, with the paper itself left out.

#### Scenario: Nearest cards are listed without the paper

- WHEN `related` is asked for a paper
- THEN the other papers follow by decreasing similarity and the limit caps them

#### Scenario: Unknown key is an error

- WHEN the key is not in the cache
- THEN the command fails and names the key

### Requirement: The commands print the rankings and measure them

`merlit embed` SHALL refresh the cache and say what it embedded and what was up to date. `merlit semantic` SHALL print each paper with its cited passages as `[@Key, PDF p. N]` or `[@Key, SI p. N]`, or the result as JSON. `merlit semantic-eval` SHALL report recall and mean reciprocal rank over a file of questions.

#### Scenario: Embed reports what it did

- WHEN `merlit embed` runs twice
- THEN the second run says it embedded 0 texts

#### Scenario: Semantic prints papers with cited passages

- WHEN `merlit semantic` runs, also with `--hybrid`
- THEN papers are printed best first, each with citations a draft can paste, and a supplement passage is cited as SI

#### Scenario: Evaluation reports recall and rank

- WHEN `semantic-eval` runs on questions with expected papers
- THEN it reports recall at 5 and 10, the mean reciprocal rank and the time per query, with and without the reranker, and a question or a file with the expected papers missing is refused
