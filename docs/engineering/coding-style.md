# Coding style

These conventions apply across the repository, including handwritten
and generated code.

## Intentional states

Every state the code handles has a known origin and a defined meaning.
Avoid speculative defensive programming.

- If you are unsure whether a value can occur, trace the code that
  produces it and the callers that pass it on.
- Handle nulls, empty strings, empty collections, zero and other special
  values only when you can explain how they arise and what they mean.
- Omit checks for conditions the preceding code already excludes.
- If application code produces an unintended state, fix the code that
  produces it. A fallback can hide the defect.

For example, an empty query result means that no records matched.
A function called only for nonempty batches needs no branch for an
empty batch.

## Errors and validation

- Return an error when an operation can fail under the conditions in
  which the application calls it. A disk write can fail even when every
  argument is valid.
- Do not add an error return to an internal function for an invalid call
  that no caller makes.
- Validate external input where it enters the system. Once a property
  has been established, rely on it for as long as it holds.

## Types and structures

- Prefer plain structures with public fields.
- Introduce a distinct type when it expresses a meaningful concept or
  prevents a significant class of mistakes. A marginal gain in type
  safety alone does not justify a wrapper.
- Where a value needs validation, provide a separate validation function.
- Omit constructors, getters and setters that only assign or return
  fields.

## Assertions and tests

Use an assertion when it checks a meaningful invariant that the
surrounding code leaves open. Omit assertions that repeat a guarantee
of the code immediately above them. Use tests to protect existing
behaviour against future changes.
