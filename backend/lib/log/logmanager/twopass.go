package logmanager

import (
	"bytes"
	"cmp"
	"context"
	"fmt"
	"log/slog"
	"runtime"
	"slices"
	"strconv"
	"sync"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/logdb"
	"github.com/parquet-go/parquet-go"
	"golang.org/x/sync/errgroup"
)

var (
	fetchParallelism = 4
	scanParallelism  = min(8, max(1, runtime.GOMAXPROCS(0)/2))
)

type thinAgg struct {
	fromN, tillN int64
	bucketFrom   int64
	bucketStep   int64
	bucketN      int
	filters      []compiledFilter
	counts       [][]int64
	bins         []levelBin
	scanned      int64
	matched      int64
}

type levelBin struct {
	val   []byte
	str   string
	li    int
	match bool
}

func (a *thinAgg) bin(val []byte) *levelBin {
	for i := range a.bins {
		if bytes.Equal(a.bins[i].val, val) {
			return &a.bins[i]
		}
	}
	level := string(val)
	v := visitRec{level: level, shredded: true, parsed: true}
	match := true
	for i := range a.filters {
		if !a.filters[i].match(&v) {
			match = false
			break
		}
	}
	a.bins = append(a.bins, levelBin{val: []byte(level), str: level, li: levelIndex(level), match: match})
	return &a.bins[len(a.bins)-1]
}

func (a *thinAgg) fresh() *thinAgg {
	return &thinAgg{fromN: a.fromN, tillN: a.tillN, bucketFrom: a.bucketFrom, bucketStep: a.bucketStep, bucketN: a.bucketN, filters: a.filters, counts: make([][]int64, len(a.counts))}
}

func (a *thinAgg) merge(o *thinAgg) {
	a.scanned += o.scanned
	a.matched += o.matched
	for li, c := range o.counts {
		if c == nil {
			continue
		}
		if a.counts[li] == nil {
			a.counts[li] = make([]int64, a.bucketN)
		}
		for bi := range c {
			a.counts[li][bi] += c[bi]
		}
	}
}

func (a *thinAgg) addBucket(t int64, li int) {
	if a.bucketN <= 0 {
		return
	}
	c := a.counts[li]
	if c == nil {
		c = make([]int64, a.bucketN)
		a.counts[li] = c
	}
	bi := int((t - a.bucketFrom) / a.bucketStep)
	if bi >= a.bucketN {
		bi = a.bucketN - 1
	}
	c[bi]++
}

func (a *thinAgg) consumeBulk(minuteStartN int64, level string, n int64) {
	b := a.bin([]byte(level))
	if !b.match {
		return
	}
	a.matched += n
	if a.bucketN > 0 {
		c := a.counts[b.li]
		if c == nil {
			c = make([]int64, a.bucketN)
			a.counts[b.li] = c
		}
		bi := int((minuteStartN - a.bucketFrom) / a.bucketStep)
		if bi >= a.bucketN {
			bi = a.bucketN - 1
		}
		c[bi] += n
	}
}

type walPlan struct {
	aggLoN       int64
	aggHiEndN    int64
	head         bool
	headSeek     StreamMarker
	headResume   bool
	tailSeek     StreamMarker
	aggMinutes   []MinuteAggregate
	levels       []string
	skipAll      bool
	matchMinutes map[int64]bool
}

func (p *walPlan) covers(t int64) bool {
	return t >= p.aggLoN && t < p.aggHiEndN
}

func planWal(snap aggSnapshot, committed StreamMarker, fromN, tillN, walNeed int64, newestFirst bool, agg *thinAgg) *walPlan {
	minuteN := int64(time.Minute)
	graceN := reorderGraceWindow.Nanoseconds()
	if len(snap.minutes) == 0 {
		return nil
	}
	aggLo := (fromN + minuteN - 1) / minuteN
	if !snap.committed.isZero() {
		aggLo = max(aggLo, snap.committed.time/minuteN+2)
	}
	hi := min((snap.maxAdded-graceN)/minuteN-1, tillN/minuteN-1)
	if hi < aggLo {
		return nil
	}
	match := make([]bool, len(snap.levels))
	for id, level := range snap.levels {
		match[id] = agg.bin([]byte(level)).match
	}
	byMinute := func(a MinuteAggregate, target int64) int { return cmp.Compare(a.minute, target) }
	loI, _ := slices.BinarySearchFunc(snap.minutes, aggLo, byMinute)
	hiI, found := slices.BinarySearchFunc(snap.minutes, hi, byMinute)
	if !found {
		hiI--
	}
	if hiI < loI {
		return nil
	}
	p := &walPlan{aggLoN: aggLo * minuteN, levels: snap.levels}
	setHead := func() {
		p.head = true
		p.headSeek, p.headResume = committed, true
		j, f := slices.BinarySearchFunc(snap.minutes, fromN/minuteN-2, byMinute)
		if !f {
			j--
		}
		if j >= 0 {
			p.headSeek, p.headResume = snap.minutes[j].start, false
		}
	}
	if newestFirst && walNeed > 0 {
		excluded := int64(0)
		cut := hiI
		for cut >= loI && excluded < walNeed {
			for id, n := range snap.minutes[cut].levelCounts {
				if match[id] {
					excluded += n
				}
			}
			cut--
		}
		if excluded >= walNeed && cut >= loI && cut >= 1 {
			p.skipAll = true
			p.aggHiEndN = (snap.minutes[cut].minute + 1) * minuteN
			p.tailSeek = snap.minutes[cut-1].start
			p.aggMinutes = snap.minutes[loI : cut+1]
			if fromN < p.aggLoN {
				setHead()
			}
			return p
		}
	}
	p.aggHiEndN = (snap.minutes[hiI].minute + 1) * minuteN
	p.aggMinutes = snap.minutes[loI : hiI+1]
	p.matchMinutes = map[int64]bool{}
	for i := range p.aggMinutes {
		for id, n := range p.aggMinutes[i].levelCounts {
			if n > 0 && id < len(match) && match[id] {
				p.matchMinutes[p.aggMinutes[i].minute] = true
				break
			}
		}
	}
	setHead()
	return p
}

func (e *queryEngine) scanWalTwoPass(ctx context.Context, committed StreamMarker, q *queryParams, agg *thinAgg, ret *retainHeap, captureK int64, trace *queryTrace) error {
	if !(committed.isZero() || agg.tillN > committed.time-reorderGraceWindow.Nanoseconds()) {
		return nil
	}
	walStart := clock()
	defer func() { trace.walDur = clock().Sub(walStart) }()
	sealed, cancel := context.WithCancel(context.Background())
	cancel()
	minuteN := int64(time.Minute)
	var plan *walPlan
	if filtersLevelOnly(q.filters) && q.deploymentVersion == 0 && (agg.bucketN == 0 || agg.bucketStep >= minuteN) {
		if snap, ok := e.spool.aggSnapshot(); ok {
			plan = planWal(snap, committed, agg.fromN, agg.tillN, captureK, q.newestFirst, agg)
		}
	}
	if plan != nil {
		for _, a := range plan.aggMinutes {
			agg.scanned += a.count
			trace.walAggRows += a.count
			for id, n := range a.levelCounts {
				if n > 0 {
					agg.consumeBulk(a.minute*minuteN, plan.levels[id], n)
				}
			}
		}
	}
	n := 0
	sc := &lineScanner{}
	visit := func(r WrappedRecord, retentionOnly bool) error {
		n++
		if n&1023 == 0 && ctx.Err() != nil {
			return ctx.Err()
		}
		trace.walRows++
		v := visitRec{rec: r.record, sc: sc}
		if !retentionOnly {
			agg.scanned++
			if v.rec.Time < agg.fromN || v.rec.Time >= agg.tillN {
				return nil
			}
			if q.deploymentVersion > 0 && v.rec.Version != q.deploymentVersion {
				return nil
			}
		}
		for fi := range q.filters {
			if !q.filters[fi].match(&v) {
				return nil
			}
		}
		if !retentionOnly {
			agg.matched++
			if agg.bucketN > 0 {
				agg.addBucket(v.rec.Time, levelIndex(v.levelValue()))
			}
		}
		ret.offer(retainedRec{rec: v.rec, level: v.level, msg: v.msg, fields: v.fields, shredded: v.shredded, fileIdx: -1})
		return nil
	}
	if plan == nil || plan.head {
		seek, resume := committed, true
		if plan != nil {
			seek, resume = plan.headSeek, plan.headResume
		}
		for r, err := range streamRecords(sealed, e.deploymentID, seek, resume) {
			if err != nil {
				return err
			}
			if plan != nil && plan.skipAll {
				if !r.m.before(plan.tailSeek) {
					break
				}
				if r.record.Time >= plan.aggLoN+reorderGraceWindow.Nanoseconds() {
					break
				}
				if plan.covers(r.record.Time) {
					continue
				}
			} else if plan != nil && plan.covers(r.record.Time) {
				if !plan.matchMinutes[r.record.Time/minuteN] {
					continue
				}
				if err := visit(r, true); err != nil {
					return err
				}
				continue
			}
			if err := visit(r, false); err != nil {
				return err
			}
		}
	}
	if plan != nil && plan.skipAll {
		for r, err := range streamRecords(sealed, e.deploymentID, plan.tailSeek, false) {
			if err != nil {
				return err
			}
			if plan.covers(r.record.Time) {
				continue
			}
			if err := visit(r, false); err != nil {
				return err
			}
		}
	}
	return nil
}

type fileKeys map[int64]map[string][]logdb.LogFileKey

type boundFilter struct {
	f     *compiledFilter
	slots []int
}

type filePlan struct {
	skip  bool
	needs []fieldNeed
	prune []rowGroupPrune
	bound []boundFilter
	plain []*compiledFilter
}

func planFile(f logdb.LogFile, filters []compiledFilter, fieldIdx []int, keys map[string][]logdb.LogFileKey, sc *lineScanner) filePlan {
	var p filePlan
	if len(fieldIdx) == 0 {
		for i := range filters {
			p.plain = append(p.plain, &filters[i])
		}
		return p
	}
	slotOf := map[fieldNeed]int{}
	fi := 0
	for i := range filters {
		cf := &filters[i]
		if fi < len(fieldIdx) && fieldIdx[fi] == i {
			fi++
		} else {
			p.plain = append(p.plain, cf)
			continue
		}
		variants := keys[cf.field]
		if len(variants) == 0 {
			if !cf.matchValue(fieldValue{}, false, sc) {
				p.skip = true
				return p
			}
			continue
		}
		bf := boundFilter{f: cf}
		prunable := cf.op == "eq" || isRangeOp(cf.op)
		var pruneSlots []int
		for _, v := range variants {
			need := fieldNeed{key: v.Key, typ: fieldType(v.Type), dense: v.Placement == placementDense}
			slot, ok := slotOf[need]
			if !ok {
				slot = len(p.needs)
				slotOf[need] = slot
				p.needs = append(p.needs, need)
			}
			bf.slots = append(bf.slots, slot)
			if need.dense && (need.typ == typeInt || need.typ == typeFloat) {
				pruneSlots = append(pruneSlots, slot)
			} else {
				prunable = false
			}
		}
		p.bound = append(p.bound, bf)
		if prunable && cf.lit.num {
			p.prune = append(p.prune, rowGroupPrune{needs: pruneSlots, lit: &cf.lit, op: cf.op})
		}
	}
	return p
}

func valueFromParquet(pv parquet.Value, typ fieldType) fieldValue {
	switch typ {
	case typeInt:
		return fieldValue{typ: typeInt, i: pv.Int64()}
	case typeFloat:
		return fieldValue{typ: typeFloat, f: pv.Double()}
	case typeBool:
		return fieldValue{typ: typeBool, b: pv.Boolean()}
	default:
		return stringValue(pv.ByteArray())
	}
}

type archiveEval struct {
	deploymentID int32
	q            *queryParams
	plan         *filePlan
	agg          *thinAgg
	ret          *retainHeap
	levelOnly    bool
	needMsg      bool
	capture      bool
	fileIdx      int
	rows         int64
	sc           *lineScanner
}

func (ev *archiveEval) consume(b *cheapBatch, n int, baseRow int64, sorted bool) bool {
	for i := 0; i < n; i++ {
		t := b.times[i]
		if sorted && t >= ev.agg.tillN {
			return true
		}
		ev.rows++
		ev.agg.scanned++
		if t < ev.agg.fromN || t >= ev.agg.tillN {
			continue
		}
		bin := ev.agg.bin(b.levels[i].ByteArray())
		if ev.levelOnly {
			if !bin.match {
				continue
			}
		} else {
			v := visitRec{rec: apigen.RawLogLine{Time: t, Deployment: ev.deploymentID}, level: bin.str, shredded: true, parsed: true, sc: ev.sc}
			if b.versions != nil {
				v.rec.Version = b.versions[i]
				v.rec.Node = b.nodes[i]
				v.rec.InstanceOrdinal = b.instances[i]
				v.rec.Run = b.runs[i]
				v.rec.Stream = b.streams[i]
				v.rec.Seq = b.seqs[i]
			}
			if ev.needMsg {
				v.msgRaw, v.hasMsgRaw = b.msgs[i].ByteArray(), true
			}
			if ev.q.deploymentVersion > 0 && v.rec.Version != ev.q.deploymentVersion {
				continue
			}
			ok := true
			for _, cf := range ev.plan.plain {
				if !cf.match(&v) {
					ok = false
					break
				}
			}
			if !ok {
				continue
			}
			for bi := range ev.plan.bound {
				bf := &ev.plan.bound[bi]
				var val fieldValue
				present := false
				for _, slot := range bf.slots {
					pv := b.fields[slot][i]
					if pv.IsNull() {
						continue
					}
					val, present = valueFromParquet(pv, ev.plan.needs[slot].typ), true
					break
				}
				if !bf.f.matchValue(val, present, ev.sc) {
					ok = false
					break
				}
			}
			if !ok {
				continue
			}
		}
		ev.agg.matched++
		ev.agg.addBucket(t, bin.li)
		if ev.capture {
			ev.ret.offer(retainedRec{
				rec: apigen.RawLogLine{
					Time:            t,
					Node:            b.nodes[i],
					InstanceOrdinal: b.instances[i],
					Run:             b.runs[i],
					Stream:          b.streams[i],
					Seq:             b.seqs[i],
					Deployment:      ev.deploymentID,
				},
				level:   bin.str,
				pending: true,
				fileIdx: ev.fileIdx,
				rowIdx:  baseRow + int64(i),
			})
		}
	}
	return false
}

func (e *queryEngine) snapshot(ctx context.Context, keys []string, fromN, tillN int64) (StreamMarker, []logdb.LogFile, fileKeys, error) {
	s := e.spool
	s.mu.Lock()
	defer s.mu.Unlock()
	var files []logdb.LogFile
	fk := fileKeys{}
	err := e.db.Tx(ctx, func(q *logdb.Queries) error {
		var err error
		files, err = q.ListLogFilesNewestFirst(ctx, int64(e.deploymentID))
		if err != nil || len(keys) == 0 {
			return err
		}
		rows, err := q.ListLogFileKeysInRange(ctx, logdb.ListLogFileKeysInRangeParams{
			DeploymentID: int64(e.deploymentID), MaxTime: fromN, MinTime: tillN, Keys: keys,
		})
		if err != nil {
			return err
		}
		for _, r := range rows {
			byKey := fk[r.FileID]
			if byKey == nil {
				byKey = map[string][]logdb.LogFileKey{}
				fk[r.FileID] = byKey
			}
			byKey[r.Key] = append(byKey[r.Key], r)
		}
		return nil
	})
	if err != nil {
		return StreamMarker{}, nil, nil, err
	}
	return s.committed, files, fk, nil
}

func (e *queryEngine) runTwoPassQuery(ctx context.Context, q queryParams) (*apigen.LogQueryResponse, error) {
	start := clock()
	fromN, tillN := q.from.UnixNano(), q.till.UnixNano()
	b := planBuckets(q.buckets, fromN, tillN)
	counts := make([][]int64, len(levelOrder))
	agg := &thinAgg{fromN: fromN, tillN: tillN, bucketFrom: b.fromN, bucketStep: b.stepN, bucketN: b.n, filters: q.filters, counts: counts}
	captureK := q.limit
	if captureK < int(fieldStatsSample) {
		captureK = int(fieldStatsSample)
	}
	ret := &retainHeap{capacity: captureK, newest: q.newestFirst}
	trace := &queryTrace{}
	fieldIdx := fieldFilterIdx(q.filters)
	var keyNames []string
	for _, i := range fieldIdx {
		keyNames = append(keyNames, q.filters[i].field)
	}
	snapStart := clock()
	committed, files, fk, err := e.snapshot(ctx, keyNames, fromN, tillN)
	trace.snapshotDur = clock().Sub(snapStart)
	if err != nil {
		return nil, err
	}
	if err := e.scanWalTwoPass(ctx, committed, &q, agg, ret, int64(captureK), trace); err != nil {
		return nil, err
	}
	var warnings []string
	needMsg := filtersNeedMsg(q.filters)
	levelOnly := filtersLevelOnly(q.filters) && q.deploymentVersion == 0
	type scanJob struct {
		fi   int
		plan filePlan
	}
	type scanResult struct {
		fs      fileScan
		warning string
		agg     *thinAgg
		ret     *retainHeap
	}
	sc := &lineScanner{}
	var jobs []scanJob
	for fi := range files {
		f := files[fi]
		if f.MaxTime < fromN || f.MinTime >= tillN {
			trace.filesPruned++
			continue
		}
		plan := planFile(f, q.filters, fieldIdx, fk[f.ID], sc)
		if plan.skip {
			trace.filesPruned++
			continue
		}
		jobs = append(jobs, scanJob{fi: fi, plan: plan})
	}
	results := make([]scanResult, len(jobs))
	g, gctx := errgroup.WithContext(ctx)
	g.SetLimit(scanParallelism)
	for ji := range jobs {
		g.Go(func() error {
			job := &jobs[ji]
			f := files[job.fi]
			res := &results[ji]
			res.agg = agg.fresh()
			res.ret = &retainHeap{capacity: captureK, newest: q.newestFirst}
			res.fs = fileScan{name: logFileName(f), mode: "capture"}
			fileStart := clock()
			needs := columnNeeds{msg: needMsg, ints: true, fields: job.plan.needs, prune: job.plan.prune}
			ev := &archiveEval{deploymentID: e.deploymentID, q: &q, plan: &job.plan, agg: res.agg, ret: res.ret, levelOnly: levelOnly, needMsg: needMsg, capture: true, fileIdx: job.fi, sc: &lineScanner{}}
			scanErr := scanArchiveColumns(gctx, archiveFilePath(e.deploymentID, f), fromN, needs, ev.consume)
			if gctx.Err() != nil {
				return gctx.Err()
			}
			if scanErr != nil {
				res.warning = fmt.Sprintf("skipped unreadable archive file %s: %v", res.fs.name, scanErr)
			}
			res.fs.rows = ev.rows
			res.fs.dur = clock().Sub(fileStart)
			return nil
		})
	}
	if err := g.Wait(); err != nil {
		return nil, err
	}
	for ri := range results {
		res := &results[ri]
		agg.merge(res.agg)
		for _, r := range res.ret.recs {
			ret.offer(r)
		}
		if res.warning != "" {
			warnings = append(warnings, res.warning)
		}
		trace.files = append(trace.files, res.fs)
	}
	e.resolvePending(ret, files, trace, &warnings)
	retained := ret.sorted()
	fieldAccums := map[string]*fieldAccum{}
	limit := q.limit
	if limit > len(retained) {
		limit = len(retained)
	}
	records := make([]apigen.LogRecord, 0, limit)
	var sampled int64
	for idx := range retained {
		r := &retained[idx]
		if r.pending {
			continue
		}
		level, msg, fields := r.level, r.msg, r.fields
		if fields == nil && len(r.rec.Line) > 0 {
			pl, pm, pf := parseLine(r.rec.Line)
			fields = pf
			if !r.shredded {
				level, msg = pl, pm
			}
		}
		if sampled < fieldStatsSample {
			sampled++
			if level != "" {
				accumField(fieldAccums, "level", level, true)
			}
			accumField(fieldAccums, "version", strconv.Itoa(int(r.rec.Version)), true)
			accumField(fieldAccums, "node", strconv.Itoa(int(r.rec.Node)), true)
			accumField(fieldAccums, "run", strconv.Itoa(int(r.rec.Run)), true)
			accumField(fieldAccums, "instance_ordinal", strconv.Itoa(int(r.rec.InstanceOrdinal)), true)
			accumField(fieldAccums, "stream", streamName(r.rec.Stream), true)
			accumFields(fieldAccums, fields, true)
		} else if len(fieldAccums) < maxFieldNames {
			accumFields(fieldAccums, fields, false)
		}
		if len(records) < q.limit {
			out := apigen.LogRecord{
				Time:            r.rec.Time,
				Level:           level,
				Msg:             msg,
				Fields:          fieldsToDisplay(fields),
				Version:         uint32(r.rec.Version),
				Stream:          r.rec.Stream,
				InstanceOrdinal: r.rec.InstanceOrdinal,
				Run:             r.rec.Run,
				Node:            uint64(r.rec.Node),
				Seq:             r.rec.Seq,
			}
			if q.includeRaw {
				out.Raw = bytes.Clone(r.rec.Line)
			}
			records = append(records, out)
		}
	}
	resp := queryResponse(&q, start, agg.scanned, agg.matched, sampled, records, fieldAccums, warnings, b, counts)
	slog.InfoContext(ctx, trace.summary(time.Duration(resp.Stats.Value.TookMs)*time.Millisecond, agg.scanned),
		"deployment", e.deploymentID)
	return resp, nil
}

func (e *queryEngine) resolvePending(ret *retainHeap, files []logdb.LogFile, trace *queryTrace, warnings *[]string) {
	byFile := map[int][]int{}
	for i := range ret.recs {
		if ret.recs[i].pending {
			byFile[ret.recs[i].fileIdx] = append(byFile[ret.recs[i].fileIdx], i)
		}
	}
	if len(byFile) == 0 {
		return
	}
	fetchStart := clock()
	sem := make(chan struct{}, fetchParallelism)
	var wg sync.WaitGroup
	var mu sync.Mutex
	for fi, idxs := range byFile {
		wg.Add(1)
		go func(fi int, idxs []int) {
			defer wg.Done()
			sem <- struct{}{}
			defer func() { <-sem }()
			slices.SortFunc(idxs, func(a, b int) int { return cmp.Compare(ret.recs[a].rowIdx, ret.recs[b].rowIdx) })
			rows := make([]int64, len(idxs))
			for k, i := range idxs {
				rows[k] = ret.recs[i].rowIdx
			}
			name := logFileName(files[fi])
			fetched, err := fetchArchiveRows(archiveFilePath(e.deploymentID, files[fi]), rows)
			if err != nil {
				mu.Lock()
				*warnings = append(*warnings, fmt.Sprintf("failed loading matched records from archive file %s: %v", name, err))
				mu.Unlock()
				return
			}
			for k, i := range idxs {
				row := fetched[k]
				rec := rowToRawLogLine(row, e.deploymentID)
				r := &ret.recs[i]
				if cmpRecordKey(&rec, &r.rec) != 0 {
					mu.Lock()
					*warnings = append(*warnings, fmt.Sprintf("archive file %s row %d changed underneath the query", name, r.rowIdx))
					mu.Unlock()
					continue
				}
				r.rec = rec
				r.level, r.msg = row.Level, row.Msg
				r.shredded = row.Level != "" || row.Msg != "" || len(row.RawMessage) == 0
				r.pending = false
			}
			mu.Lock()
			trace.fetchRows += int64(len(idxs))
			mu.Unlock()
		}(fi, idxs)
	}
	wg.Wait()
	trace.fetchDur = clock().Sub(fetchStart)
}
