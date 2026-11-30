# The kiki Reference

This directory is the implementation reference for kiki ([`kk`](book/appendix-a-glossary.md#kk)), a tool that helps one developer run several AI [coding agents](book/appendix-a-glossary.md#ext-agent) in one [repo](book/appendix-a-glossary.md#ext-repository).

The book defines what kiki must do, what it must not do, and what belongs in [v1](book/01-orientation.md#what-v1-must-do), the first version. Nothing is built yet. If a requirement is unclear, report it as a documentation bug.

Start with the [Abstract](book/00-abstract.md) and [Orientation](book/01-orientation.md). If you meet a term you do not know, follow its link to the [Glossary](book/appendix-a-glossary.md).

## Reading order

Read the chapters in order. Use the appendices to look things up.

1. [Abstract](book/00-abstract.md)
2. [Orientation](book/01-orientation.md)
3. [Invariants](book/02-invariants.md)
4. [Threads](book/03-threads.md)
5. [Authority](book/04-authority.md)
6. [Cascade](book/05-cascade.md)
7. [Transcript](book/06-transcript.md) (after v1)
8. [Arriving](book/07-publishing.md)
9. [Metadata evolution](book/08-metadata.md) (after v1)
10. [Commands](book/09-commands.md)
11. [Interface](book/10-interface/)
12. [Configuration](book/11-configuration.md)
13. [Observability](book/12-observability.md)
14. [Architecture](book/13-architecture/)
15. [Testing](book/14-testing.md)
16. [Build sequencing](book/15-build-sequencing.md)
17. [Roadmap](book/16-roadmap.md)
18. [Decisions](book/17-decisions/)

Appendices:

- [Appendix A: Glossary](book/appendix-a-glossary.md)
- [Appendix B: User stories](book/appendix-b-user-stories.md)
- [Appendix C: Naming](book/appendix-c-naming.md)

## Authority

The numbered chapters and appendices are the contract: the rules in force now. The Decisions chapter holds older reasons and does not set rules.

The [project journal](https://github.com/skeswa/kiki/tree/main/journal) holds investigations, evidence, and the [numbered decision log](https://github.com/skeswa/kiki/blob/main/journal/decisions/README.md). A change to behavior or scope must also update the chapter that owns it.

When two chapters conflict, the one higher in this list wins:

1. [Invariants](book/02-invariants.md)
2. Scope, in [Orientation](book/01-orientation.md#what-v1-must-do)
3. The chapters on behavior:
   - [Threads](book/03-threads.md)
   - [Authority](book/04-authority.md)
   - [Cascade](book/05-cascade.md)
   - [Arriving](book/07-publishing.md)
   - [Commands](book/09-commands.md)
   - [Interface](book/10-interface/)
   - [Configuration](book/11-configuration.md)
   - [Observability](book/12-observability.md)
4. [User stories](book/appendix-b-user-stories.md), which say what people want and which the stricter chapters must satisfy
5. [Architecture](book/13-architecture/)
6. [Testing](book/14-testing.md), [Build sequencing](book/15-build-sequencing.md), [Roadmap](book/16-roadmap.md), [Decisions](book/17-decisions/), and the remaining chapters and appendices

## Language

Four words set rules, in the sense of [RFC 2119](https://datatracker.ietf.org/doc/html/rfc2119), a short standard for requirement words:

- **must** and **must not** are absolute;
- **should** is a strong recommendation;
- **may** marks something that is allowed and optional.

Some claims are marked **documented, not yet tested**. They come from reading another tool's documentation. The [observations](book/15-build-sequencing.md#observations) test them.
