package localinputs

const (
	KindSecret     int64 = 1
	KindPlainValue int64 = 2
)

// Row is the sealed input exchanged with the worker over the local pipe.
type Row struct {
	Kind, RefID, RefVersion int64
	Ciphertext, Nonce       []byte
	FetchedAt               int64
}
