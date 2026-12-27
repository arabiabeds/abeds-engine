package grpcapi

// Random messages of every abeds.v1 type, encoded deterministically, for the
// Rust side to decode and encode again. Synthetic values, fixed seeds.
//
//	V1_GOLDEN_DIR=... go test ./internal/grpcapi -run TestParityWire

import (
	"bytes"
	"compress/gzip"
	"encoding/hex"
	"encoding/json"
	"math"
	"math/rand/v2"
	"os"
	"path/filepath"
	"sort"
	"testing"

	"google.golang.org/protobuf/encoding/protowire"
	"google.golang.org/protobuf/proto"
	"google.golang.org/protobuf/reflect/protoreflect"
	"google.golang.org/protobuf/reflect/protoregistry"
)

type wireFiller struct {
	r *rand.Rand
	// maxEntries bounds a map; edges allows -0, and empty map keys and values.
	maxEntries int
	edges      bool
}

var wireStrings = []string{"a", "Riyadh", "الرياض", "<b>&\"", "line\nbreak", "\x00", "😀", "2099-03-01", "x\u2028y"}

func (f *wireFiller) scalar(fd protoreflect.FieldDescriptor, nonZero bool) protoreflect.Value {
	pick := func(n int) int {
		if nonZero {
			return 1 + f.r.IntN(n-1)
		}
		return f.r.IntN(n)
	}
	switch fd.Kind() {
	case protoreflect.BoolKind:
		return protoreflect.ValueOfBool(nonZero || f.r.IntN(2) == 1)
	case protoreflect.StringKind:
		return protoreflect.ValueOfString(append([]string{""}, wireStrings...)[pick(len(wireStrings)+1)])
	case protoreflect.BytesKind:
		return protoreflect.ValueOfBytes([][]byte{{}, {0}, []byte(`{"a": 1}`), {0xff, 0xfe}}[pick(4)])
	case protoreflect.Int32Kind:
		return protoreflect.ValueOfInt32([]int32{0, 1, -1, 127, 128, math.MaxInt32, math.MinInt32}[pick(7)])
	case protoreflect.Int64Kind:
		return protoreflect.ValueOfInt64([]int64{0, 1, -1, 300, 1 << 40, math.MaxInt64, math.MinInt64}[pick(7)])
	case protoreflect.DoubleKind:
		v := []float64{0, 1, -1.5, 300.05, math.MaxFloat64, math.SmallestNonzeroFloat64, math.Inf(1), math.NaN(), f.r.NormFloat64() * 1000}[pick(9)]
		if v != v && f.maxEntries > 1 {
			v = 1 // these are compared as messages, and NaN equals nothing
		}
		if v == 0 && f.edges {
			v = math.Copysign(0, -1)
		}
		return protoreflect.ValueOfFloat64(v)
	}
	panic("kind " + fd.Kind().String())
}

func (f *wireFiller) fill(m protoreflect.Message, depth int) {
	fields := m.Descriptor().Fields()
	for i := range fields.Len() {
		fd := fields.Get(i)
		isMessage := fd.Kind() == protoreflect.MessageKind
		switch {
		case fd.IsMap():
			mp := m.Mutable(fd).Map()
			for range f.r.IntN(f.maxEntries + 1) {
				mp.Set(f.scalar(fd.MapKey(), !f.edges).MapKey(), f.scalar(fd.MapValue(), !f.edges))
			}
		case fd.IsList():
			list := m.Mutable(fd).List()
			for range f.r.IntN(3) {
				if !isMessage {
					list.Append(f.scalar(fd, false))
				} else if depth > 0 {
					f.fill(list.AppendMutable().Message(), depth-1)
				}
			}
		case isMessage:
			if depth > 0 && f.r.IntN(3) > 0 {
				f.fill(m.Mutable(fd).Message(), depth-1)
			}
		default:
			if f.r.IntN(4) > 0 {
				m.Set(fd, f.scalar(fd, false))
			}
		}
	}
}

type wireRow struct {
	Type string `json:"type"`
	Kind string `json:"kind"`
	Hex  string `json:"hex"`
}

func TestParityWire(t *testing.T) {
	dir := os.Getenv("V1_GOLDEN_DIR")
	if dir == "" {
		t.Skip("V1_GOLDEN_DIR is not set")
	}
	var types []protoreflect.MessageType
	protoregistry.GlobalTypes.RangeMessages(func(mt protoreflect.MessageType) bool {
		if mt.Descriptor().ParentFile().Package() == "abeds.v1" && !mt.Descriptor().IsMapEntry() {
			types = append(types, mt)
		}
		return true
	})
	sort.Slice(types, func(i, j int) bool { return types[i].Descriptor().FullName() < types[j].Descriptor().FullName() })

	var out bytes.Buffer
	zw := gzip.NewWriter(&out)
	enc := json.NewEncoder(zw)
	kinds := []struct {
		name    string
		n, maps int
		edges   bool
		unknown bool
	}{{"plain", 40, 1, false, false}, {"maps", 10, 5, false, false}, {"edges", 10, 3, true, false}, {"unknown", 3, 1, false, true}}
	for i, mt := range types {
		for k, kind := range kinds {
			f := &wireFiller{r: rand.New(rand.NewPCG(uint64(i), uint64(k))), maxEntries: kind.maps, edges: kind.edges}
			for range kind.n {
				m := mt.New()
				f.fill(m, 3)
				raw, err := proto.MarshalOptions{Deterministic: true}.Marshal(m.Interface())
				if err != nil {
					t.Fatal(err)
				}
				if kind.unknown {
					raw = protowire.AppendVarint(protowire.AppendTag(raw, 9000, protowire.VarintType), 7)
					again := mt.New().Interface()
					if err := proto.Unmarshal(raw, again); err != nil {
						t.Fatal(err)
					}
					if kept, _ := proto.Marshal(again); len(kept) != len(raw) {
						t.Fatalf("%s: Go dropped the unknown field", mt.Descriptor().FullName())
					}
				}
				if err := enc.Encode(wireRow{string(mt.Descriptor().Name()), kind.name, hex.EncodeToString(raw)}); err != nil {
					t.Fatal(err)
				}
			}
		}
	}
	if err := zw.Close(); err != nil {
		t.Fatal(err)
	}
	t.Logf("%d message types", len(types))
	if err := os.WriteFile(filepath.Join(dir, "grpc_messages.jsonl.gz"), out.Bytes(), 0o644); err != nil {
		t.Fatal(err)
	}
}
