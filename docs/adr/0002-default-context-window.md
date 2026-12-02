# A run always has a context window

Status: accepted.

A run uses a context window of **128,000 tokens** unless the reader names another window;
client-managed summarization therefore begins at the three-quarter threshold of **96,000**.
Previously an unnamed window disabled capacity admission and automatic summarization: a declared,
overridable default makes that protection available without requiring the reader to know the
model's window first, at the cost of using less context on larger models until they name theirs.
The default is not model discovery and can differ from a smaller model's actual capacity.

The config keeps only the reader's declaration, while one accessor supplies the window in force
to consumers. Applying or launching an unchanged config never persists the default, so future
defaults do not become stale declarations in readers' files.
