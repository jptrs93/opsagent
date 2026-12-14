package main

import (
	"io"
	"math/rand/v2"
)

type Connection struct {
	ConnectionID        uint64
	ApplicationThreadID uint64
	TenantID            string
}

type RequestMsg struct {
	Connection        Connection
	InternalRequestID uint64
	Msg               any
}

type ReplyMsg struct {
	Connection        Connection
	InternalRequestID uint64
	Msg               any
}

type EngineThreadPool struct {
	Threads []EngineThread
}

type StateEngine struct {
	TenantID string
}

type EngineThread struct {
	Inbox              chan RequestMsg
	OutboundRouter     *OutboundRouter
	Signals            chan any
	Connections        []Connection
	TenantEngines      []StateEngine
	CommitResults      chan any
	InProgressRequests []RequestMsg // do we need this all request that are waiting on commit / durability acknowledge? A request id removed from here once reply is sent , could double as subscription record (keep original sub request) or subs seperate mechanism
}

type ApplicationThread struct {
	ID                      uint64
	Inbox                   chan ReplyMsg
	IOConnections           []IOConnection
	IOConnectionAssignments chan IOConnection
	Outbox                  *InboundRouter
}

type IOConnection struct {
	Send               io.Writer
	Receive            chan []byte // logically represents some bytes arriving not necessarily a whole message
	Buffer             []byte
	InternalConnection Connection // or just an ID and we keep separate
	// possible state
}
type InboundRouter struct {
	Inboxes map[string]chan RequestMsg
}

func (r *InboundRouter) Send(msg RequestMsg) {
	for id, inbox := range r.Inboxes {
		if id == msg.Connection.TenantID {
			inbox <- msg
			break
		}
	}
}

type OutboundRouter struct {
	ApplicationThreadInboxes map[uint64]chan ReplyMsg
}

func (r *OutboundRouter) Send(msg ReplyMsg) {
	for id, inbox := range r.ApplicationThreadInboxes {
		if id == msg.Connection.ApplicationThreadID {
			inbox <- msg
			break
		}
	}
}

type ApplicationThreadPool struct {
	Threads []ApplicationThread
}

func (a *ApplicationThread) Accept(connection IOConnection) {
	a.IOConnectionAssignments <- connection
}

func (a *ApplicationThread) Run() {
	for {
		select {
		case newConn := <-a.IOConnectionAssignments:
			internalConn := Connection{
				ConnectionID:        uint64(rand.Int64()), // connection ID scheme still to be decided possibly its set prior to assignment to application thread and carried on the IOConnection and could just be a counter.
				ApplicationThreadID: a.ID,
				TenantID:            "",
			}
			a.IOConnections = append(a.IOConnections, newConn)
		case data := <-a.IOConnections[0].Receive: // note : here in go we'd need to build dynamic select case over IO connect but this is just demonstrative
			conn := a.IOConnections[0]
			conn.Buffer = append(conn.Buffer, data...) // unsure on optimal buffering strategy if taken care of for us underneath
			// if full message
			// decode message (application is protocol aware! It understands operations groups etc..)
			// resolve, validate and set tenant ID
			// do value local validation
			// assign internal request ID
			r := RequestMsg{}
			a.Outbox.Send(r)
			// note: read queries will also happen via the same mechanism. The engine will perform the query and send result either as a single reply object with the full result bytes if small or rejection. Or it returns a stream of small replies tied to the same internal request ID making up a larger result and final one with marker saying its last. Or it for large results it returns some sort of direct handle to the result byte stream that application thread just connects directly through.
			// some read style queries may not require going to the engine at all in which case the application thread may do just evaluate and return directly but most likely even for such cases the application thread will send a message to the engine to confirm access. Or for example for the github validation it passes the request and the engine replies with the unsealed token and the application thread does the validation. So some of the messages between application thread and engine are more like a discussion on the request or the engine supplying the info for the application thread to then produce the result itself. Rather than all messages being the engine purely answering the request.

		}
	}
}

func (a *EngineThread) Run() {
	for {
		select {
		case msg := <-a.Inbox:
			// add to internal connections list
			//
		case signal := <-a.Signals:
			// this represents the pathway for timer based actions / the deadline
		case commitResult := <-a.CommitResults:
			// individual receipts + blocks / state tree deltas to then resolved to relevant subscribers
			reply := ReplyMsg{}
			a.OutboundRouter.Send(reply)
		}
	}
}

func architectureExplorationMain() {

	applicationPool := ApplicationThreadPool{}
	enginePool := EngineThreadPool{}

	// lets assume for now tenants are known upfront at start up and differ dynamically adding / removing tenants
	tennantConfig := []any{}
	for _ = range tennantConfig {
		enginePool.Threads = append(enginePool.Threads, EngineThread{})
	}
	for _, a := range applicationPool.Threads {
		go a.Run()
	}
	for _, e := range enginePool.Threads {
		go e.Run()
	}
	// setup server and start listening
	// on new connection assign it to a random application thread
}
