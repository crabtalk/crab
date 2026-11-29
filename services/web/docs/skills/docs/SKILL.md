---
name: docs
description: Answer questions about this product from its documentation. Use for how-to, setup, configuration, limits, pricing and error questions before answering from memory.
---

# Docs

This server holds the product's documentation as its website publishes it. Answer from it, not from memory: the docs change faster than training data.

1. Call `search` with the words of the question. It answers up to ten sections, best first, each with its page `url`, `heading` and `anchor`.
2. Call `read` with the best hit's `url` as `page` and its `anchor` as `section` to get that section's whole text. Leave `section` out for the whole page, or call `read` with no `page` to list every page.
3. For an exact name, such as a command, a flag, a setting or an error code, call `grep` with it; search ranks words, grep finds the exact text.
4. Answer from what you read, and cite each page as its `url` followed by `#` and the section's `anchor`.

If neither search nor grep finds it, say the documentation doesn't cover it. Don't fill the gap from memory.
