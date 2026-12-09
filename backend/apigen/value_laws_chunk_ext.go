package apigen

func (k *LogChunk) checkValue(c *ValueCheck, at At) {
	if k.DeploymentID > 1<<31-1 {
		c.law(LawReportedLogChunkDeploymentIdFits31Bits, at.F(2))
	}
	if k.Level < 1 || k.Level > 2 {
		c.law(LawReportedLogChunkLevelRange, at.F(5))
	}
	if k.MinTime > k.MaxTime {
		c.law(LawReportedLogChunkLogChunkTimeRange, at.F(7), at.F(8))
	}
	lawChunkRows(c, at.F(9), k.RowCount)
	lawChunkBytes(c, at.F(10), k.SizeBytes)
	if len(k.Sha256) != 32 {
		c.notOfType(at.F(11))
	}
	k.Location.checkValue(c, at.F(12))
}

func (k *DeploymentMetricsChunk) checkValue(c *ValueCheck, at At) {
	if k.DeploymentID > 1<<31-1 {
		c.law(LawReportedDeploymentMetricsChunkDeploymentIdFits31Bits, at.F(2))
	}
	lawPositiveU32(c, at.F(5), k.Seq)
	if k.MinTime > k.MaxTime {
		c.law(LawReportedDeploymentMetricsChunkDeploymentMetricsChunkTimeRange, at.F(6), at.F(7))
	}
	lawChunkRows(c, at.F(8), k.RowCount)
	lawChunkBytes(c, at.F(9), k.SizeBytes)
	if len(k.Sha256) != 32 {
		c.notOfType(at.F(10))
	}
	k.Location.checkValue(c, at.F(11))
}

func (k *NodeMetricsChunk) checkValue(c *ValueCheck, at At) {
	lawPositiveU32(c, at.F(4), k.Seq)
	if k.MinTime > k.MaxTime {
		c.law(LawReportedNodeMetricsChunkNodeMetricsChunkTimeRange, at.F(5), at.F(6))
	}
	lawChunkRows(c, at.F(7), k.RowCount)
	lawChunkBytes(c, at.F(8), k.SizeBytes)
	if len(k.Sha256) != 32 {
		c.notOfType(at.F(9))
	}
	k.Location.checkValue(c, at.F(10))
}

func (l *ChunkLocation) checkValue(c *ValueCheck, at At) {
	if !l.Local && !l.Archive.Present {
		c.law(LawReportedChunkLocationHeldSomewhere, at)
	}
}

func lawChunkBytes(c *ValueCheck, at At, v uint64) {
	if v > 1<<40 {
		c.law(LawReportedChunkBytesAtMostOneTebibyte, at)
	}
}

func lawChunkRows(c *ValueCheck, at At, v uint64) {
	if v > 1<<40 {
		c.law(LawReportedChunkRowsAtMostTwoToThe40, at)
	}
}
