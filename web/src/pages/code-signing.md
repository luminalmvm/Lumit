---
layout: ../layouts/Prose.astro
title: Code signing policy
kicker: The small print
description: How Lumit's Windows builds are signed.
updated: 29 December 2026
---

Windows builds aren't signed yet. Lumit is applying for free code signing provided by
[SignPath.io](https://signpath.io), certificate by [SignPath Foundation](https://signpath.org).

## What gets signed

The Windows installer and Lumit's own programs inside it. Each is built on GitHub's machines from the
[public source](https://github.com/luminalmvm/Lumit). Files from other projects, such as FFmpeg, keep their own
signature or none.

## Who does what

- **Committers and reviewers:** [luminalmvm](https://github.com/luminalmvm). Every change from anyone else is
  reviewed before it's merged.
- **Approver:** [luminalmvm](https://github.com/luminalmvm), who approves each release before it's signed.

## Privacy

Lumit sends anonymous telemetry unless you turn it off. It asks the first time it opens, and nothing is sent before
that. The [privacy page](/privacy) says what is stored.
