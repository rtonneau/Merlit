# External services

## Purpose

Merlit asks Crossref and OpenAlex, and uses an API key for each. This spec owns which Crossref pool a request goes to, how requests are paced, retried and cached, how API keys are kept, the connection tests, and the rule that no secret is ever printed. The agents' use of Crossref is in `task-batches`, and the Contact e-mail and key settings screens in `dashboard`.

## Requirements

### Requirement: The Crossref pool follows what is set

Crossref requests SHALL use the Metadata Plus pool when an API key is set, else the Polite pool when a Contact e-mail is set, else the Public pool. The e-mail SHALL come from `CROSSREF_MAILTO`, else the machine's settings file, and an address not shaped `local@domain.tld` SHALL be ignored with one warning.

#### Scenario: Public when nothing is set

- WHEN there is no key and no Contact e-mail
- THEN requests go to the Public pool with no `mailto` and no key

#### Scenario: Polite from the machine settings

- WHEN the machine's settings file has a Contact e-mail
- THEN requests go to the Polite pool and carry it as `mailto` and in the User-Agent, URL-encoded

#### Scenario: Environment e-mail beats the settings

- WHEN both `CROSSREF_MAILTO` and the settings file give an address
- THEN the environment's is used

#### Scenario: Key gives Plus and keeps the e-mail

- WHEN an API key is set
- THEN the pool is Plus, the key is sent in the `crossref-api-key` header as a bearer token, and the e-mail is still sent

#### Scenario: Malformed e-mail is ignored with one warning

- WHEN an address is malformed in the environment or the settings
- THEN it is ignored with one warning that does not repeat it, and the next source is tried

#### Scenario: Rejected key falls back once

- WHEN Crossref answers 401 to a request with the key
- THEN one warning is printed, the key is dropped for the rest of the run, the request is sent again without it, and a 401 with no key is an error

### Requirement: Requests are paced, retried and cached

One Crossref request SHALL run at a time, paced by the limits Crossref reports, and a 429 or 503 SHALL be retried a few times with a growing wait. Successful answers SHALL be cached for 30 days in the state folder, unless `--no-cache`.

#### Scenario: Rate limit is retried with backoff

- WHEN Crossref answers 429 or 503
- THEN the request is retried up to four times after the Retry-After seconds, at most 60, else 1, 2, 4 and 8 seconds, and then fails as rate-limited or as an error

#### Scenario: Pacing follows the limits Crossref reports

- WHEN a response gives its rate limit and interval
- THEN the next request of that kind waits interval over limit, and before any response the Public limits apply

#### Scenario: Cached answer skips the network

- WHEN the same request is made again within 30 days
- THEN the cached answer is returned, it is shared whatever the `mailto`, and it holds no e-mail

#### Scenario: Cache expires and can be bypassed

- WHEN an answer is older than 30 days, or `--no-cache` is given
- THEN the network is asked again, and with `--no-cache` nothing is read or written

#### Scenario: Only successful answers are cached

- WHEN Crossref answers 404
- THEN the answer is not cached and the next request asks again

#### Scenario: Format is part of the cache key

- WHEN the same work is asked as JSON and as BibTeX
- THEN each is a separate request and a separate cache entry

### Requirement: Crossref commands report and exit predictably

`merlit crossref status|test|work|search|bibtex` SHALL print the pool in use without any secret, and exit 0 when it worked, 1 on an error, 2 on bad usage and 3 when the DOI is not on Crossref.

#### Scenario: Status names the pool and no secret

- WHEN `status` runs
- THEN it shows the pool, the e-mail and where the key comes from, never the key, in text or in JSON

#### Scenario: Work is trimmed unless full

- WHEN `work` runs
- THEN the metadata is trimmed to the useful fields unless `--full` is given, and `search` lists candidate works and `bibtex` prints the entry

#### Scenario: Unknown DOI exits 3

- WHEN the DOI is not on Crossref
- THEN the command exits 3 and suggests resolving it at doi.org

#### Scenario: Error exits 1 without secrets

- WHEN a request fails
- THEN the command exits 1 and the message holds neither the key nor the e-mail, and bad usage exits 2

#### Scenario: Connection test checks the pool

- WHEN `test` runs
- THEN it sends one uncached request, never retried, and reports the pool Crossref says it used, the limits and a message, and is not ok when that pool is not the expected one

#### Scenario: Connection test reports a rejected key

- WHEN the key is rejected
- THEN the report says so and that the Public pool will be used, and holds no key

### Requirement: API keys are kept outside the files

An API key SHALL be read from its environment variable, else from the OS keyring, and SHALL never be written to a file of the Data root or printed. `merlit apikeys set` SHALL store a key read from standard input and `clear` SHALL remove it.

#### Scenario: Environment wins over the keyring

- WHEN a key is set in both
- THEN the environment's, trimmed, is used and is reported as `env`

#### Scenario: A key stored by the old tools is still found

- WHEN only the entry of the earlier Python tools exists
- THEN it is used and reported as `keyring`, and this tool's own entry is read first when both exist

#### Scenario: Set writes only this tool's entry

- WHEN a key is set
- THEN it is trimmed and stored under this tool's entry only, and the command prints the status without the value

#### Scenario: Clear removes both entries

- WHEN a key is cleared
- THEN both entries are removed, and clearing an absent key is fine

#### Scenario: Bad values are refused

- WHEN the key name is unknown, or the value is empty or holds white space
- THEN nothing is stored and the command exits 2 for a name and 1 for a value

#### Scenario: Status never holds a value

- WHEN `status` runs, in text or JSON
- THEN each key is shown as set or not set with its source, and a failing keyring reads as not set

#### Scenario: Mistral key is read, not managed

- WHEN the OCR key is looked up
- THEN `MISTRAL_API_KEY` wins, else the entry of the Python keyring is read, and `apikeys` neither shows nor stores it

### Requirement: The OpenAlex key can be tested

`merlit openalex test` SHALL send one uncached request, never retried, and report whether the key is accepted, rejected, absent or the service failed, with the daily budget when it is known.

#### Scenario: Accepted key reports the budget

- WHEN a key is set and OpenAlex accepts it
- THEN the state is `accepted`, with the key's daily budget, what remains and when it resets, and the command exits 0

#### Scenario: Rejected key is reported without the key

- WHEN OpenAlex answers 401
- THEN the state is `rejected` and the message holds no key

#### Scenario: No key reports the shared budget

- WHEN no key is set
- THEN an unauthenticated request reports the free budget shared by the IP address, with the state `no_key`
