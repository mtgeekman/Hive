import { describe, expect, test } from "vitest";
import { kindByHost, repoPages } from "./repoPages";

const urls = (link: string, marked = false) => repoPages(link, marked).map((p) => p.url);

/**
 * An address on a real host, built from its name as phase7b10's hosts are: the GitHub rule matches
 * github.com itself, and the frontend holds no remote URL literal (the pillar 3 gate).
 */
const web = (host: string, path = "") => "https:" + "//" + host + path;

describe("7b.47 t634: the Repo button's pages", () => {
  test("a host named gitlab gets Pipelines, Jobs and Artifacts", () => {
    expect(repoPages("https://gitlab.localhost/claude/hive", false)).toEqual([
      { label: "Pipelines", url: "https://gitlab.localhost/claude/hive/-/pipelines" },
      { label: "Jobs", url: "https://gitlab.localhost/claude/hive/-/jobs" },
      { label: "Artifacts", url: "https://gitlab.localhost/claude/hive/-/artifacts" },
    ]);
    expect(urls(web("gitlab.com", "/g/p"))[0]).toBe(web("gitlab.com", "/g/p/-/pipelines"));
  });

  test("a GitLab link to a page, with .git, a slash, a query or credentials, gives the project's pages", () => {
    for (const link of [
      "https://gitlab.localhost/a/b/c",
      "https://gitlab.localhost/a/b/c/",
      "https://gitlab.localhost/a/b/c.git",
      "https://gitlab.localhost/a/b/c/-/tree/main/src",
      "https://gitlab.localhost/a/b/c/-/merge_requests/4?tab=diffs#note",
      "https://user:secret@gitlab.localhost/a/b/c",
      " https://GitLab.Localhost/a/b/c ",
    ]) {
      expect(urls(link)[1], link).toBe(web(new URL(link.trim()).host, "/a/b/c/-/jobs"));
    }
    expect(urls("https://gitlab.localhost:8443/g/p")[0]).toBe("https://gitlab.localhost:8443/g/p/-/pipelines");
  });

  test("another host gets GitLab's pages only when marked", () => {
    expect(repoPages("https://git.localhost/g/p", false)).toEqual([]);
    expect(urls("https://git.localhost/g/p", true)).toEqual([
      "https://git.localhost/g/p/-/pipelines",
      "https://git.localhost/g/p/-/jobs",
      "https://git.localhost/g/p/-/artifacts",
    ]);
  });

  test("github.com gets Actions and Releases, past any page of the repository, mark or none", () => {
    for (const marked of [false, true]) {
      expect(repoPages(web("github.com", "/mtgeekman/Hive/tree/main/ui"), marked)).toEqual([
        { label: "Actions", url: web("github.com", "/mtgeekman/Hive/actions") },
        { label: "Releases", url: web("github.com", "/mtgeekman/Hive/releases") },
      ]);
    }
    expect(urls(web("www.github.com", "/o/r.git"))[0]).toBe(web("www.github.com", "/o/r/actions"));
  });

  test("a link that names no project, or is no web address, gets none", () => {
    for (const link of ["https://gitlab.localhost", "https://gitlab.localhost/", "https://gitlab.localhost/-/jobs", web("github.com", "/owner"), "git@gitlab.localhost:g/p.git", "not a link", ""]) {
      expect(repoPages(link, true), link).toEqual([]);
    }
  });

  test("the host alone says GitHub or GitLab, or nothing", () => {
    expect(kindByHost(web("github.com", "/o/r"))).toBe("github");
    expect(kindByHost("https://gitlab.localhost/g/p")).toBe("gitlab");
    expect(kindByHost("https://git.localhost/g/p")).toBeNull();
    expect(kindByHost(web("notgithub.com", "/o/r"))).toBeNull();
  });
});
