// Package pq is the primary database's SQL layer. Every query is a method on
// *Queries, and nothing outside this package holds a database handle. The
// state.Engine above it owns the write lock, transactions, the scheduler,
// and publication, and delegates all SQL here; Tx runs a function against a
// transaction-bound *Queries.
//
// sql/ holds the schema. A table is created in its final form, and a change
// of form is a conversion of the storage format.
package pq
