# bathyal CLI

Official command-line interface for the [Bathyal](https://bathyal.ai) API.

## Installation

Download a prebuilt archive from [GitHub Releases](https://github.com/zerolith-inc/bathyal-sdk/releases) and verify its checksum against `SHA256SUMS`.

## Usage

```sh
# Authenticate (or export BATHYAL_API_KEY)
bathyal auth login
bathyal auth status

# Search indexed onion pages and Telegram posts
bathyal search "example.com" --limit 20
bathyal search --objective "Find recent ransomware victims in healthcare" --mode hybrid --excerpts
bathyal search "example.com" --json

# Fetch a live v3 onion page or archived snapshot
bathyal fetch "http://example...onion/"

# Extract structured victims, listings, posts, identifiers, and IOCs
bathyal extract --version-id 101 --types victims,posts
bathyal extract --url "http://example...onion/" --json

# Read an archived version
bathyal versions get 101

# Manage monitors and webhook hits
bathyal monitors list
bathyal monitors hits
```

See the [repository README](https://github.com/zerolith-inc/bathyal-sdk/blob/main/README.md) for development and release details.
