# Publishing

`kk publish` publishes a [thread](appendix-a-glossary.md#thread) to GitHub through [`gh`](https://cli.github.com/), GitHub's official command-line tool. (A thread is kiki's unit of work: a themed sequence of [revisions](appendix-a-glossary.md#ext-revision).) The flag surface lives in [Commands](09-commands.md#kk-publish); this chapter owns the behavior.

Publishing is the moment local work becomes visible to reviewers. It opens a [pull request](https://docs.github.com/en/pull-requests) (PR), a request to merge a branch that others can review. That boundary is why PR prose belongs to the human. It is also why the [agent](appendix-a-glossary.md#ext-agent) [transcript](appendix-a-glossary.md#thread-transcript) is never used as input to template generation or to later AI drafting.

Stack-aware publishing is the first [v1.x](appendix-a-glossary.md#v1-x-polish) workflow planned after the coordination [acceptance slice](appendix-a-glossary.md#acceptance-slice) (kiki's first shippable milestone). No acceptance-slice lifecycle or [cascade](appendix-a-glossary.md#cascade-reconciliation) operation requires `gh`, a GitHub account, or network access.

## Defaults

This section lists what `kk publish` does when you give it no extra instructions. It also says how kiki makes sure it pushes exactly the [commit](appendix-a-glossary.md#ext-commit) that was approved.

- [PRs](appendix-a-glossary.md#ext-pull-request) open as drafts by default. Opening one ready-for-review requires an explicit flag.
- When a [thread](appendix-a-glossary.md#thread) is stacked on a parent, its PR base, the branch the PR [merges](appendix-a-glossary.md#ext-merge) into, is the parent thread's branch. (A thread is stacked on a parent when it [follows](appendix-a-glossary.md#follows) that parent thread.)
- Unstacked, detached, or parentless threads use the repo default branch as the base.
- If a parent is unpublished, `kk publish` publishes the unpublished ancestors (the parent, its own parent, and so on) first, top-down.
- Each PR in a stack publish gets its own editor session, top-down.

PR base resolution:

At publish time, kiki resolves the repo default branch through `gh repo view --json defaultBranchRef`. kiki evaluates the child's base rule after publishing any required ancestors. So a parent branch published moments earlier can become the child's PR base in the same top-down publish flow.

Stack publish:

Publishing is manual by default. Configurable eager modes, which act without being asked, may later push or open draft PRs automatically. Even then, exploratory (trial) threads should not become reviewer-facing merely because they exist.

### Pinning the head before the push

Before presenting the publish plan for approval, kiki does two things in order:

1. It probes (checks the files of) each [workspace](appendix-a-glossary.md#workspace) whose [checkpoint](appendix-a-glossary.md#checkpoint-placement) the stack needs. If tracked edits need preparation, it names the workspace and stops. The caller can run [`kk thread snapshot`](09-commands.md#kk-thread-snapshot) separately and request a new publish plan.
2. It then pins (fixes on) the current [operation](https://docs.jj-vcs.dev/latest/operation-log/) view and the exact `thread_head_commit_id`, the commit at the [thread](appendix-a-glossary.md#thread)'s [live head](appendix-a-glossary.md#live-head).

It checks that the [owned stack](appendix-a-glossary.md#owned-stack) is linear, one straight chain of commits, as v1 requires. It includes that head in the [plan digest](appendix-a-glossary.md#plan-digest) (a [hash](https://en.wikipedia.org/wiki/Cryptographic_hash_function) of the plan).

### The checkpoint target

Publish pushes the thread [bookmark](appendix-a-glossary.md#bookmark), so it first picks where the bookmark should go. A bookmark is [jj](appendix-a-glossary.md#ext-jj)'s named pointer to a revision. The place is the [checkpoint target](appendix-a-glossary.md#checkpoint-target) for the [pinned head](#pinning-the-head-before-the-push), chosen by the one rule in [Threads](03-threads.md#what-a-checkpoint-does):

- It is the head itself, unless the head is empty and undescribed.
- For an empty, undescribed head, kiki walks back along the [owned chain](appendix-a-glossary.md#owned-stack) to the nearest [commit](appendix-a-glossary.md#ext-commit) that is not both empty and undescribed. jj leaves such an empty commit behind after `jj commit`, and it has nothing to publish.
- If the walk leaves the owned chain without finding one, publish refuses with "nothing to checkpoint".

### The description check

[jj](appendix-a-glossary.md#ext-jj) refuses to push a commit that has no description. So publish checks first, before it places the [bookmark](appendix-a-glossary.md#bookmark). It looks at every commit the push would send: the [checkpoint target](appendix-a-glossary.md#checkpoint-target) and each [commit](appendix-a-glossary.md#ext-commit) below it on the [owned chain](appendix-a-glossary.md#owned-stack) that the [remote](appendix-a-glossary.md#ext-remote) does not have yet.

If any of those commits has no description, publish refuses and names the commits. Nothing is placed and nothing is pushed. Once the descriptions are added, `kk publish` is run again.

### Placing the bookmark and pushing

After approval, and immediately before pushing, kiki proves that the [head](appendix-a-glossary.md#thread-head) is unchanged. It then checkpoints the [thread bookmark](appendix-a-glossary.md#bookmark) to the [checkpoint target](appendix-a-glossary.md#checkpoint-target).

That checkpoint is an explicit placement (see [checkpoint placement](appendix-a-glossary.md#checkpoint-placement)). It records the placement and resets the [expected bookmark target](appendix-a-glossary.md#expected-bookmark-target) to the pushed commit. Like every checkpoint, it only moves the bookmark forward along the [owned chain](appendix-a-glossary.md#owned-stack).

Four things stop the push:

- An unresolved bookmark [projection issue](appendix-a-glossary.md#projection-issue) ([`BookmarkMissing`](appendix-a-glossary.md#bookmarkmissing), [`BookmarkMoved`](appendix-a-glossary.md#bookmarkmoved), [`BookmarkConflicted`](appendix-a-glossary.md#bookmarkconflicted), or [`CheckpointAbandoned`](appendix-a-glossary.md#checkpointabandoned)) blocks the checkpoint. So kiki never pushes through a bookmark whose target it cannot explain.
- A [checkpoint relationship](appendix-a-glossary.md#checkpoint-relationship) of `ahead` or `diverged` blocks the checkpoint, because the placement would move the bookmark backward or sideways. Publish stays blocked until a caller applies [`choose-bookmark-target`](appendix-a-glossary.md#choose-bookmark-target).
- A commit without a description fails [the description check](#the-description-check) above.
- If the head has changed, the approval is invalid and kiki regenerates the plan.

kiki never pushes whichever older commit the bookmark happened to retain.

## PR text

This section says where the [PR](appendix-a-glossary.md#ext-pull-request)'s title and body come from, and who owns them afterward. The short version: kiki fills in a plain template, and after that the words belong to the human.

The first publishing release opens a [deterministic](appendix-a-glossary.md#ext-deterministic), human-editable PR title/body template. Deterministic means the same input always gives the same text.

- The template is built from explicit command input and non-transcript [thread](appendix-a-glossary.md#thread) metadata.
- It performs no [model](appendix-a-glossary.md#ext-model) call.

AI drafting is deferred; it ships with the metadata execution loop, which writes names and descriptions (see [Metadata Evolution](08-metadata.md)). Once it ships, it may draft from the diff and publishable thread metadata, and only after explicit invocation.

The [transcript](appendix-a-glossary.md#thread-transcript) is never input to PR drafting.

After PR creation, the title and body are human territory. kiki does not silently overwrite them. In the first publishing release, `kk publish --refresh` explicitly regenerates the deterministic template. After AI drafting ships, the command must state which generator it will invoke before asking for approval.

## GitHub events

After a [PR](appendix-a-glossary.md#ext-pull-request) exists, things happen to it on GitHub: it gets merged, closed, tested, or commented on. This section says how kiki will react to each event, and how publishing is authenticated and approved.

[Polling](appendix-a-glossary.md#ext-polling), comments, [CI](https://en.wikipedia.org/wiki/Continuous_integration) (continuous integration, automated checks on each change) presentation (showing check results), and automatic [merge](appendix-a-glossary.md#ext-merge) handling are later [v1.x](appendix-a-glossary.md#v1-x-polish) work, after manual publishing.

- **Merged PR:** kiki notifies and updates thread/PR state. Still later, auto-archive may propose closing the merged [thread](appendix-a-glossary.md#thread): a [toast](appendix-a-glossary.md#toast) whose `review` action opens the ordinary close approval card. (A toast is a small pop-up notice.) Auto-archive never closes a thread by itself; a close always consumes a [one-shot approval](09-commands.md#foreground-approval-flow).
- **Closed without merge:** kiki notifies only.
- **CI state change:** kiki notifies only.
- **Review comment:** kiki exposes it read-only through [`kk thread comments`](09-commands.md#kk-thread-comments).
- **External [force-push](appendix-a-glossary.md#ext-force-push):** someone rewrote the [remote](appendix-a-glossary.md#ext-remote) branch's history from outside kiki. kiki marks remote divergence (the remote and local histories no longer agree) and requires explicit reconciliation.

### Backend and authentication

The first publishing release uses [`gh`](appendix-a-glossary.md#ext-gh) as the GitHub backend. The architecture keeps this behind a `GitHubBackend` [trait](https://doc.rust-lang.org/book/ch10-02-traits.html), a swappable interface, so a direct [REST or GraphQL](https://docs.github.com/en/rest/about-the-rest-api/comparing-githubs-rest-api-and-graphql-api) backend can replace it later. (REST and GraphQL are the two kinds of web [API](appendix-a-glossary.md#ext-api) that GitHub offers.)

kiki reuses the `gh` authentication already on the user's machine.

- [`kk init`](09-commands.md#kk-init) never requires or validates it.
- `kk publish` performs the required [preflight](appendix-a-glossary.md#preflight), a check that changes nothing. It covers the repository and the authentication, and it runs immediately before kiki makes remote changes.
- [`kk doctor --github`](09-commands.md#kk-doctor) offers the same check without publishing.
- kiki does not introduce separate GitHub [credentials](appendix-a-glossary.md#ext-credential) in [v1.x](appendix-a-glossary.md#v1-x-polish).

### Approval

Publishing is externally visible, so it always uses the [two-phase](appendix-a-glossary.md#ext-two-phase) [approval flow](09-commands.md#foreground-approval-flow): kiki builds a plan, and pushes only after that exact plan is approved (see [human approval](appendix-a-glossary.md#human-approval)).

The approval comes from one of two places:

- **A person.** The presenter shows the plan at a foreground terminal, and the person confirms it.
- **A policy rule.** [`kkd`](appendix-a-glossary.md#kkd) issues a [`PolicyApproval`](appendix-a-glossary.md#policy-approval) when a rule in the activated [automation policy](appendix-a-glossary.md#automation-policy) allows the plan (see [Authority](04-authority.md#policyapproval)). The rule must name the [`publish`](11-configuration.md#operations) operation, and it must accept the `externally-visible` [risk label](appendix-a-glossary.md#risk-label), which every publish plan carries. `publish` rules arrive with this feature.

[`BeginApproval`](appendix-a-glossary.md#beginapproval) returns these items. The presenter shows them to a person, and [`kk`](appendix-a-glossary.md#kk) prints them when a rule approves the plan:

- the exact [thread heads](appendix-a-glossary.md#thread-head);
- checkpoints;
- resolved [remotes](appendix-a-glossary.md#ext-remote)/bases;
- [PR](appendix-a-glossary.md#ext-pull-request) text [hashes](appendix-a-glossary.md#ext-hash);
- the operation; and
- security-relevant flags.

An approval covers one PR or one stack plan. It cannot authorize a later refresh, [force-push](appendix-a-glossary.md#ext-force-push), comment, changed text, or different stack. That holds for both kinds of approval: each later action is a new plan, and it needs its own approval.

Publishing with no person present is available only through such a rule. kiki is [headless](appendix-a-glossary.md#headless), so `kk publish` needs no attached [terminal view](appendix-a-glossary.md#terminal-view), but it never opens an editor without a terminal: the caller passes `--no-edit`. Without a terminal and without a rule that allows the plan, `kk publish` [fails closed](appendix-a-glossary.md#fail-closed) with [exit code](09-commands.md#exit-codes) 3 and pushes nothing. There is still no `--yes` flag and no reusable approval.
