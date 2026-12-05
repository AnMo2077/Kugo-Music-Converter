package handler

import (
	"context"
	"errors"
	"fmt"
	"sync"
	"testing"
	"time"

	"kugo-music-converter/internal/qqmeta"
)

type fakeMetadataClient struct {
	mu          sync.Mutex
	lookupCalls int
	coverCalls  int
	lookupFn    func(call int) (*qqmeta.Track, error)
	coverFn     func(call int) ([]byte, error)
}

func (f *fakeMetadataClient) Lookup(_ context.Context, songMID string) (*qqmeta.Track, error) {
	f.mu.Lock()
	f.lookupCalls++
	call := f.lookupCalls
	f.mu.Unlock()
	if f.lookupFn != nil {
		return f.lookupFn(call)
	}
	return &qqmeta.Track{
		SongMID:  songMID,
		Title:    "Test Song",
		Artists:  []string{"Test Artist"},
		Album:    "Test Album",
		AlbumMID: "000testalbum00",
	}, nil
}

func (f *fakeMetadataClient) Cover(_ context.Context, track *qqmeta.Track, _ int) ([]byte, error) {
	f.mu.Lock()
	f.coverCalls++
	call := f.coverCalls
	f.mu.Unlock()
	if f.coverFn != nil {
		return f.coverFn(call)
	}
	return []byte{0xFF, 0xD8, 0xFF, 0xE0}, nil
}

func (f *fakeMetadataClient) calls() (int, int) {
	f.mu.Lock()
	defer f.mu.Unlock()
	return f.lookupCalls, f.coverCalls
}

func unavailableErr() error {
	return fmt.Errorf("%w: upstream timeout", qqmeta.ErrUnavailable)
}

func TestMetadataSessionCachesLookups(t *testing.T) {
	client := &fakeMetadataClient{}
	session := newQQMetaSession(client)

	for i := 0; i < 2; i++ {
		if _, err := session.Lookup(context.Background(), "000testsongmid"); err != nil {
			t.Fatalf("lookup %d: %v", i, err)
		}
	}
	if lookups, _ := client.calls(); lookups != 1 {
		t.Fatalf("lookup calls = %d, want 1", lookups)
	}
}

func TestMetadataSessionCachesFailures(t *testing.T) {
	client := &fakeMetadataClient{lookupFn: func(int) (*qqmeta.Track, error) {
		return nil, unavailableErr()
	}}
	session := newQQMetaSession(client)

	_, firstErr := session.Lookup(context.Background(), "000testsongmid")
	_, secondErr := session.Lookup(context.Background(), "000testsongmid")
	if !errors.Is(firstErr, qqmeta.ErrUnavailable) || !errors.Is(secondErr, qqmeta.ErrUnavailable) {
		t.Fatalf("unexpected errors: %v / %v", firstErr, secondErr)
	}
	if lookups, _ := client.calls(); lookups != 1 {
		t.Fatalf("lookup calls = %d, want 1", lookups)
	}
}

func TestMetadataSessionStopsAfterRepeatedFailures(t *testing.T) {
	client := &fakeMetadataClient{lookupFn: func(int) (*qqmeta.Track, error) {
		return nil, unavailableErr()
	}}
	session := newQQMetaSession(client)

	for i := 0; i < metadataFailureLimit; i++ {
		if _, err := session.Lookup(context.Background(), fmt.Sprintf("mid-%d", i)); err == nil {
			t.Fatalf("lookup %d unexpectedly succeeded", i)
		}
	}
	if _, err := session.Lookup(context.Background(), "mid-after-limit"); !errors.Is(err, errMetadataSkipped) {
		t.Fatalf("lookup after limit error = %v, want errMetadataSkipped", err)
	}
	if lookups, _ := client.calls(); lookups != metadataFailureLimit {
		t.Fatalf("lookup calls = %d, want %d", lookups, metadataFailureLimit)
	}
}

func TestMetadataSessionIgnoresNotFoundForBreaker(t *testing.T) {
	client := &fakeMetadataClient{lookupFn: func(int) (*qqmeta.Track, error) {
		return nil, fmt.Errorf("%w: unknown song", qqmeta.ErrNotFound)
	}}
	session := newQQMetaSession(client)

	for i := 0; i < metadataFailureLimit+1; i++ {
		if _, err := session.Lookup(context.Background(), fmt.Sprintf("mid-%d", i)); !errors.Is(err, qqmeta.ErrNotFound) {
			t.Fatalf("lookup %d error = %v, want ErrNotFound", i, err)
		}
	}
	if lookups, _ := client.calls(); lookups != metadataFailureLimit+1 {
		t.Fatalf("lookup calls = %d, want %d", lookups, metadataFailureLimit+1)
	}
}

func TestMetadataSessionCachesCoverByAlbum(t *testing.T) {
	client := &fakeMetadataClient{}
	session := newQQMetaSession(client)

	first := &qqmeta.Track{AlbumMID: "album-1", SongMID: "song-1"}
	second := &qqmeta.Track{AlbumMID: "album-1", SongMID: "song-2"}
	for _, track := range []*qqmeta.Track{first, second} {
		if _, err := session.Cover(context.Background(), track, 500); err != nil {
			t.Fatalf("cover: %v", err)
		}
	}
	if _, covers := client.calls(); covers != 1 {
		t.Fatalf("cover calls = %d, want 1", covers)
	}
}

func TestMetadataSessionStopsCoverAfterRepeatedFailures(t *testing.T) {
	client := &fakeMetadataClient{coverFn: func(int) ([]byte, error) {
		return nil, unavailableErr()
	}}
	session := newQQMetaSession(client)

	for i := 0; i < metadataCoverFailures; i++ {
		track := &qqmeta.Track{AlbumMID: fmt.Sprintf("album-%d", i)}
		if _, err := session.Cover(context.Background(), track, 500); err == nil {
			t.Fatalf("cover %d unexpectedly succeeded", i)
		}
	}
	if _, err := session.Cover(context.Background(), &qqmeta.Track{AlbumMID: "album-after-limit"}, 500); !errors.Is(err, errMetadataSkipped) {
		t.Fatalf("cover after limit error = %v, want errMetadataSkipped", err)
	}
	if _, covers := client.calls(); covers != metadataCoverFailures {
		t.Fatalf("cover calls = %d, want %d", covers, metadataCoverFailures)
	}
}

func TestMetadataSessionSharesConcurrentLookup(t *testing.T) {
	client := &fakeMetadataClient{lookupFn: func(int) (*qqmeta.Track, error) {
		time.Sleep(30 * time.Millisecond)
		return &qqmeta.Track{Title: "Test Song"}, nil
	}}
	session := newQQMetaSession(client)

	var wg sync.WaitGroup
	for i := 0; i < 8; i++ {
		wg.Add(1)
		go func() {
			defer wg.Done()
			if _, err := session.Lookup(context.Background(), "000testsongmid"); err != nil {
				t.Errorf("lookup: %v", err)
			}
		}()
	}
	wg.Wait()
	if lookups, _ := client.calls(); lookups != 1 {
		t.Fatalf("lookup calls = %d, want 1", lookups)
	}
}
