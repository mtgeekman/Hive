"""The GitHub mirror's history filter (mirror:github), run inside a `git clone --mirror`.

Every commit loses CLAUDE.md (any folder's), .claude/, spike/ and docs/reconcile/ (the
doc-reconcile skill's claims and results, which mean nothing outside the user's own setup). fixtures/ goes too, unless
`--keep-fixtures`: then every version of every fixture in history is scrubbed (fixture_scrub.py)
and the run fails, before anything is pushed, on one that still holds the user's own data.
Without --keep-fixtures the result is the same history the earlier one-line filter-repo call made.
"""
import os
import sys

import git_filter_repo as fr

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from fixture_scrub import scrub  # noqa: E402


def main(argv):
    keep_fixtures = "--keep-fixtures" in argv
    args = [
        "--invert-paths",
        "--path", "CLAUDE.md",
        "--path-glob", "*/CLAUDE.md",
        "--path", ".claude/",
        "--path", "spike/",
        "--path", "docs/reconcile/",
    ]
    if not keep_fixtures:
        args += ["--path", "fixtures/"]
    options = fr.FilteringOptions.parse_args(args)
    if not keep_fixtures:
        fr.RepoFilter(options).run()
        return
    done = {}

    def file_info(filename, mode, blob_id, value):
        if not filename.startswith(b"fixtures/"):
            return filename, mode, blob_id
        if blob_id not in done:
            data = value.get_contents_by_identifier(blob_id)
            clean = scrub(filename, data)
            done[blob_id] = blob_id if clean is data else value.insert_file_with_contents(clean)
        return filename, mode, done[blob_id]

    fr.RepoFilter(options, file_info_callback=file_info).run()


if __name__ == "__main__":
    main(sys.argv[1:])
