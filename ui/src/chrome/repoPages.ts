// The Repo button's menu (7b.47, t634, the user's choices of 2026-12-08): a GitLab repository's
// Pipelines, Jobs and Artifacts pages, and a GitHub one's Actions and Releases, made from the link
// the notes keep. Hive asks no server what it is (pillar 3): a host on github.com is GitHub, a host
// with "gitlab" in its name is GitLab, and so is any other the user marks as one in the notes.

export type RepoKind = "gitlab" | "github";

export interface RepoPage {
  label: string;
  url: string;
}

const GITLAB_PAGES: [string, string][] = [
  ["Pipelines", "/-/pipelines"],
  ["Jobs", "/-/jobs"],
  ["Artifacts", "/-/artifacts"],
];

const GITHUB_PAGES: [string, string][] = [
  ["Actions", "/actions"],
  ["Releases", "/releases"],
];

function parse(link: string): URL | null {
  try {
    const url = new URL(link.trim());
    return url.protocol === "https:" || url.protocol === "http:" ? url : null;
  } catch {
    return null;
  }
}

/** What the link's host alone says the repository is: GitHub, GitLab, or nothing known. */
export function kindByHost(link: string): RepoKind | null {
  const url = parse(link);
  if (url === null) return null;
  const host = url.hostname.toLowerCase();
  if (host === "github.com" || host === "www.github.com") return "github";
  return host.includes("gitlab") ? "gitlab" : null;
}

/**
 * The project's own address from a link to it or to any of its pages, with no credentials, query
 * or fragment: on GitLab everything from `/-/` on goes (a project may sit in nested groups), on
 * GitHub everything past the owner and the name; then a trailing `.git` or `/`. None for a link
 * that names no project.
 */
function projectAddress(url: URL, kind: RepoKind): string | null {
  let path = url.pathname;
  if (kind === "gitlab") {
    const cut = path.indexOf("/-/");
    if (cut >= 0) path = path.slice(0, cut);
  } else {
    path = `/${path.split("/").filter(Boolean).slice(0, 2).join("/")}`;
    if (path.split("/").length < 3) return null;
  }
  path = path.replace(/\/+$/, "").replace(/\.git$/i, "");
  if (path === "" || path === "/") return null;
  return `${url.protocol}//${url.host}${path}`;
}

/** The pages the Repo button's menu offers for `link`, none when it is neither GitLab nor GitHub. */
export function repoPages(link: string, markedGitlab: boolean): RepoPage[] {
  const url = parse(link);
  if (url === null) return [];
  const kind = kindByHost(link) ?? (markedGitlab ? "gitlab" : null);
  if (kind === null) return [];
  const base = projectAddress(url, kind);
  if (base === null) return [];
  return (kind === "gitlab" ? GITLAB_PAGES : GITHUB_PAGES).map(([label, tail]) => ({ label, url: base + tail }));
}
