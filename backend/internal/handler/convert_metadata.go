package handler

import (
	"context"
	"errors"
	"path/filepath"
	"strings"
	"sync"
	"time"

	"kugo-music-converter/internal/algo/qmcfile"
	"kugo-music-converter/internal/logger"
	"kugo-music-converter/internal/qqmeta"
)

const (
	metadataLookupTimeout = 8 * time.Second
	metadataCoverTimeout  = 8 * time.Second
	metadataApplyTimeout  = 60 * time.Second
	metadataFailureLimit  = 3
	metadataCoverFailures = 2
)

// errMetadataSkipped is returned once a batch disabled a lookup stage after
// repeated failures. Callers treat it as "skip quietly", not as an error.
var errMetadataSkipped = errors.New("metadata stage skipped after repeated failures")

type metadataClient interface {
	Lookup(context.Context, string) (*qqmeta.Track, error)
	Cover(context.Context, *qqmeta.Track, int) ([]byte, error)
}

// qqMetaSession caches metadata results for one conversion batch and stops
// issuing network requests after repeated transport failures.
type qqMetaSession struct {
	client metadataClient

	mu      sync.Mutex
	lookups map[string]*qqMetaLookup
	covers  map[string]*qqMetaCover

	lookupFailures int
	coverFailures  int
	lookupStopped  bool
	coverStopped   bool
}

type qqMetaLookup struct {
	done  chan struct{}
	track *qqmeta.Track
	err   error
}

type qqMetaCover struct {
	done chan struct{}
	data []byte
	err  error
}

func newQQMetaSession(client metadataClient) *qqMetaSession {
	return &qqMetaSession{
		client:  client,
		lookups: make(map[string]*qqMetaLookup),
		covers:  make(map[string]*qqMetaCover),
	}
}

// Lookup returns a cached result for songMID and shares one in-flight request
// between concurrent workers.
func (s *qqMetaSession) Lookup(ctx context.Context, songMID string) (*qqmeta.Track, error) {
	s.mu.Lock()
	if s.lookupStopped {
		s.mu.Unlock()
		return nil, errMetadataSkipped
	}
	if cached, ok := s.lookups[songMID]; ok {
		s.mu.Unlock()
		select {
		case <-ctx.Done():
			return nil, ctx.Err()
		case <-cached.done:
			return cached.track, cached.err
		}
	}

	entry := &qqMetaLookup{done: make(chan struct{})}
	s.lookups[songMID] = entry
	s.mu.Unlock()

	track, err := s.client.Lookup(ctx, songMID)
	entry.track, entry.err = track, err
	close(entry.done)

	if err == nil {
		s.mu.Lock()
		s.lookupFailures = 0
		s.mu.Unlock()
		return track, nil
	}
	s.recordLookupFailure(err)
	return nil, err
}

// Cover caches covers per album and stops downloading after repeated failures.
func (s *qqMetaSession) Cover(ctx context.Context, track *qqmeta.Track, size int) ([]byte, error) {
	if track == nil {
		return nil, qqmeta.ErrNotFound
	}
	key := track.AlbumMID
	if key == "" {
		key = track.SingerMID
	}
	if key == "" {
		key = track.SongMID
	}

	s.mu.Lock()
	if s.coverStopped {
		s.mu.Unlock()
		return nil, errMetadataSkipped
	}
	if cached, ok := s.covers[key]; ok {
		s.mu.Unlock()
		select {
		case <-ctx.Done():
			return nil, ctx.Err()
		case <-cached.done:
			return cached.data, cached.err
		}
	}

	entry := &qqMetaCover{done: make(chan struct{})}
	s.covers[key] = entry
	s.mu.Unlock()

	data, err := s.client.Cover(ctx, track, size)
	entry.data, entry.err = data, err
	close(entry.done)

	if err == nil {
		s.mu.Lock()
		s.coverFailures = 0
		s.mu.Unlock()
		return data, nil
	}
	s.recordCoverFailure(err)
	return nil, err
}

func (s *qqMetaSession) recordLookupFailure(err error) {
	if !metadataUnavailable(err) {
		return
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	s.lookupFailures++
	if s.lookupFailures >= metadataFailureLimit && !s.lookupStopped {
		s.lookupStopped = true
		logger.Warnf("QQ 音乐元数据接口连续失败 %d 次，本批次剩余文件跳过标签写入", s.lookupFailures)
	}
}

func (s *qqMetaSession) recordCoverFailure(err error) {
	if !metadataUnavailable(err) {
		return
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	s.coverFailures++
	if s.coverFailures >= metadataCoverFailures && !s.coverStopped {
		s.coverStopped = true
		logger.Warnf("QQ 音乐封面接口连续失败 %d 次，本批次剩余文件不再下载封面", s.coverFailures)
	}
}

func metadataUnavailable(err error) bool {
	if err == nil {
		return false
	}
	if errors.Is(err, context.Canceled) {
		return false
	}
	return errors.Is(err, qqmeta.ErrUnavailable) || errors.Is(err, context.DeadlineExceeded)
}

// embedQQMusicMetadata writes QQ Music tags and cover art into a finished
// output file. Failures are logged and never abort the conversion itself.
func (h *ConvertHandler) embedQQMusicMetadata(ctx context.Context, sourcePath, outputPath string, req *convertRequest, progress func(string, int)) {
	if h == nil || req == nil || !req.EmbedMetadata || h.qqmeta == nil || req.meta == nil {
		return
	}
	if !isModernQMCExt(sourcePath) {
		return
	}
	info, err := qmcfile.Inspect(sourcePath)
	if err != nil || info.Kind != qmcfile.KindMusicEx || info.Metadata == nil {
		return
	}
	songMID := strings.TrimSpace(info.Metadata.MediaMID)
	if songMID == "" {
		return
	}

	if progress != nil {
		progress("metadata", 90)
	}

	lookupCtx, lookupCancel := context.WithTimeout(ctx, metadataLookupTimeout)
	track, err := req.meta.Lookup(lookupCtx, songMID)
	lookupCancel()
	if err != nil {
		if !errors.Is(err, errMetadataSkipped) {
			logger.Warnf("QQ 音乐元数据查询失败: file=%s err=%v", filepath.Base(outputPath), err)
		}
		return
	}

	var cover []byte
	if qqmeta.SupportsEmbeddedCover(filepath.Ext(outputPath)) {
		coverCtx, coverCancel := context.WithTimeout(ctx, metadataCoverTimeout)
		data, coverErr := req.meta.Cover(coverCtx, track, 500)
		coverCancel()
		if coverErr != nil {
			if !errors.Is(coverErr, errMetadataSkipped) {
				logger.Warnf("QQ 音乐封面下载失败: file=%s err=%v", filepath.Base(outputPath), coverErr)
			}
		} else {
			cover = data
		}
	}

	applyCtx, applyCancel := context.WithTimeout(ctx, metadataApplyTimeout)
	defer applyCancel()
	if err := h.qqmeta.Apply(applyCtx, h.ffmpegPath, outputPath, track, cover); err != nil {
		logger.Warnf("QQ 音乐元数据写入失败: file=%s err=%v", filepath.Base(outputPath), err)
		return
	}
	logger.Infof("已写入 QQ 音乐元数据: file=%s title=%s", filepath.Base(outputPath), track.Title)
}
