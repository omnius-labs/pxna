# Library Mutation Terms

Part of [terms.md](../terms.md).
This document holds the reasons for the names of terms confined to Library mutation.
The term list and the boundaries with neighboring terms are in the parent.

<a id="t-library-mutation"></a>
## Library mutation

**Why this name**
`LibraryMutation` names the whole lifetime of one operation: its commits, including removals and moves, and its completion after a partial failure.
`Writer` was rejected because it suggests a handle that writes bytes and leaves those responsibilities implicit.
