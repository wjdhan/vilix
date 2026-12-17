# Text objects

After an Operator, a Text object describes the text to act on. For instance, `diw` deletes the inner word; `ci"` changes the text inside double quotes. In Visual mode, type the object to select its extent.

With a matching tree-sitter grammar and textobject query, these objects follow the syntax tree. `a` takes the whole object, `i` its inside. For example, `daf` deletes the enclosing function and `ciC` rewrites a comment.

| Keys | Object | Inside is |
| --- | --- | --- |
| `af`, `if` | Function | its body |
| `ac`, `ic` | Class or type definition | its body |
| `aa`, `ia` | Argument or parameter | the argument without its comma |
| `aC`, `iC` | Comment | one comment; `aC` takes the comments that follow one another |
| `aT`, `iT` | Test | the body of the test function |
| `ae`, `ie` | Entry of a data structure: a member of an object, an element of an array | its key or its value |
| `ax`, `ix` | (X)HTML element | what is between its tags |

Which of these a language has depends on its query: Rust has an `ae` for an element of an array and no `ie`. Where the object is not around the cursor, or the buffer has no grammar, the Operator is given up and nothing changes. A count takes the object that many out (`d2af` deletes the function around the function), and in Visual mode typing the object again does the same.

Two more objects need no query:

| Keys | Object |
| --- | --- |
| `am`, `im` | The nearest pair of brackets around the cursor, with or without the brackets. With a grammar the pairs are those of the syntax tree: the quotes of a string are a pair, and a bracket inside a string is none. A count takes the pair that many out. |
| `ag`, `ig` | The lines of the change against the last commit that the cursor is in. Both keys take the same lines. Lines that were removed are no text to take. |

`c` is the class and `t` stays Vim's tag object, so the comment is on `C`; Helix has the type on `t` and the comment on `c`. After `d`, an object that leaves nothing but blanks on its first and last line takes those lines with it, as any motion does in Vim; select it first (`vafd`) to delete exactly the object.

See the [keymap](./keymap.md#operator-pending-mode) for the Oracle's objects, and [syntax-aware motions](./syntax-aware-motions.md) for going to the next or previous object.
