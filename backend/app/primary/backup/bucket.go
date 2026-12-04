package backup

import (
	"context"
	"errors"
	"fmt"
	"io"
	"path"
	"strings"

	"github.com/aws/aws-sdk-go-v2/aws"
	"github.com/aws/aws-sdk-go-v2/service/s3"
	"github.com/aws/aws-sdk-go-v2/service/s3/types"
	"github.com/jptrs93/opsagent/backend/lib/s3util"
)

// Object is a file of the bucket. Key is relative to the backup path.
type Object struct {
	Key  string
	Size int64
}

// Bucket is the backup path of a bucket. Every key is relative to it.
type Bucket interface {
	// Dirs lists the names of the directories directly under the backup path.
	Dirs(ctx context.Context) ([]string, error)
	// List lists every object under dir.
	List(ctx context.Context, dir string) ([]Object, error)
	Put(ctx context.Context, key string, body io.ReadSeeker, size int64) error
	Get(ctx context.Context, key string) (io.ReadCloser, error)
	Delete(ctx context.Context, keys []string) error
}

type s3Bucket struct {
	client *s3.Client
	bucket string
	prefix string
}

func newS3Bucket(cfg Config) (Bucket, error) {
	client := s3util.NewClient(s3util.Config{AccessKeyID: cfg.AccessKeyID, SecretAccessKey: cfg.SecretAccessKey, Region: cfg.Region, Endpoint: cfg.Endpoint})
	return &s3Bucket{client: client, bucket: cfg.Bucket, prefix: strings.Trim(cfg.Path, "/")}, nil
}

func (b *s3Bucket) key(rel string) string { return path.Join(b.prefix, rel) }

func (b *s3Bucket) dirPrefix(rel string) string {
	if p := b.key(rel); p != "" && p != "." {
		return p + "/"
	}
	return ""
}

func (b *s3Bucket) rel(key string) string {
	if b.prefix == "" {
		return key
	}
	return strings.TrimPrefix(key, b.prefix+"/")
}

func (b *s3Bucket) Dirs(ctx context.Context) ([]string, error) {
	prefix := b.dirPrefix("")
	pages := s3.NewListObjectsV2Paginator(b.client, &s3.ListObjectsV2Input{
		Bucket:    aws.String(b.bucket),
		Prefix:    aws.String(prefix),
		Delimiter: aws.String("/"),
	})
	var dirs []string
	for pages.HasMorePages() {
		page, err := pages.NextPage(ctx)
		if err != nil {
			return nil, err
		}
		for _, p := range page.CommonPrefixes {
			dirs = append(dirs, strings.TrimSuffix(strings.TrimPrefix(aws.ToString(p.Prefix), prefix), "/"))
		}
	}
	return dirs, nil
}

func (b *s3Bucket) List(ctx context.Context, dir string) ([]Object, error) {
	pages := s3.NewListObjectsV2Paginator(b.client, &s3.ListObjectsV2Input{
		Bucket: aws.String(b.bucket),
		Prefix: aws.String(b.dirPrefix(dir)),
	})
	var out []Object
	for pages.HasMorePages() {
		page, err := pages.NextPage(ctx)
		if err != nil {
			return nil, err
		}
		for _, obj := range page.Contents {
			out = append(out, Object{Key: b.rel(aws.ToString(obj.Key)), Size: aws.ToInt64(obj.Size)})
		}
	}
	return out, nil
}

func (b *s3Bucket) Put(ctx context.Context, key string, body io.ReadSeeker, size int64) error {
	_, err := b.client.PutObject(ctx, &s3.PutObjectInput{
		Bucket:        aws.String(b.bucket),
		Key:           aws.String(b.key(key)),
		Body:          body,
		ContentLength: aws.Int64(size),
		ContentType:   aws.String("application/octet-stream"),
	})
	return err
}

func (b *s3Bucket) Get(ctx context.Context, key string) (io.ReadCloser, error) {
	out, err := b.client.GetObject(ctx, &s3.GetObjectInput{Bucket: aws.String(b.bucket), Key: aws.String(b.key(key))})
	if err != nil {
		return nil, err
	}
	return out.Body, nil
}

func (b *s3Bucket) Delete(ctx context.Context, keys []string) error {
	for len(keys) > 0 {
		n := min(len(keys), 1000)
		ids := make([]types.ObjectIdentifier, 0, n)
		for _, k := range keys[:n] {
			ids = append(ids, types.ObjectIdentifier{Key: aws.String(b.key(k))})
		}
		out, err := b.client.DeleteObjects(ctx, &s3.DeleteObjectsInput{
			Bucket: aws.String(b.bucket),
			Delete: &types.Delete{Objects: ids, Quiet: aws.Bool(true)},
		})
		if err != nil {
			return err
		}
		if len(out.Errors) > 0 {
			var errs []error
			for _, e := range out.Errors {
				errs = append(errs, fmt.Errorf("delete %s: %s", aws.ToString(e.Key), aws.ToString(e.Message)))
			}
			return errors.Join(errs...)
		}
		keys = keys[n:]
	}
	return nil
}
