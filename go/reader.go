// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

package iplore

import (
	"encoding/binary"
	"encoding/json"
	"errors"
	"fmt"
	"maps"
	"math/big"
	"net/netip"
	"os"
	"reflect"
	"slices"
	"sort"
	"strconv"
	"strings"
	"sync/atomic"
)

type column struct {
	Kind    string
	Scale   float64
	Vocab   string
	Flags   string
	Link    string
	Section int
}

type table struct {
	Keys    *int
	Columns map[string]column
}

type section struct {
	Encoding string
	Block    int
	Lzma     [3]uint
	Offsets  []int
	Firsts   []string
	Family   int
}

type field struct {
	Name string
	Path []string
}

type header struct {
	Dictionary   int
	Fields       []field
	Vocabularies map[string][]string
	Tables       map[string]table
	Sections     []section
}

type key struct{ high, low uint64 }

type block struct {
	ints    integers
	keys    keys
	strings []string
}

// integers and keys take only the bytes they need: most columns hold small numbers
type integers struct {
	width int
	bytes []byte
}

func pack(values []uint32) integers {
	width := 1
	for value := max(1, slices.Max(append(values, 0))); value >= 1<<8; value >>= 8 {
		width++
	}
	packed := integers{width, make([]byte, 0, len(values)*width)}
	for _, value := range values {
		for range width {
			packed.bytes = append(packed.bytes, byte(value))
			value >>= 8
		}
	}
	return packed
}

func (i integers) length() int { return len(i.bytes) / i.width }

func (i integers) at(index int) uint64 {
	var value uint64
	for shift, part := range i.bytes[index*i.width : (index+1)*i.width] {
		value |= uint64(part) << (8 * shift)
	}
	return value
}

type keys struct {
	short []uint32
	long  []key
}

func (k keys) length() int { return len(k.short) + len(k.long) }

func (k keys) at(index int) key {
	if k.long != nil {
		return k.long[index]
	}
	return key{0, uint64(k.short[index])}
}

type node struct {
	parent      int
	section     int
	hostSection int
	column      column
	vocabulary  []string
}

type plan struct {
	spine, hosts int
	links        []node
	leaves       []leaf
}

type leaf struct {
	node
	field []int
}

// Reader answers from an .ipl file without the network. It is safe for concurrent use.
type Reader struct {
	bytes     []byte
	dataStart int
	header    header
	firsts    [][]key
	plans     [2]plan
	cache     [][]atomic.Pointer[block]
	about     map[string]any
}

// ErrFormat is returned for a file that is no .ipl file or needs a newer version.
var ErrFormat = errors.New("not an iplore v1 file")

// Open reads an .ipl file. Open it once and keep it.
func Open(path string) (*Reader, error) {
	bytes, err := os.ReadFile(path)
	if err != nil {
		return nil, err
	}
	return NewReader(bytes)
}

// NewReader reads the content of an .ipl file, which must not change afterwards.
func NewReader(bytes []byte) (*Reader, error) {
	if len(bytes) < 12 || string(bytes[:8]) != "IPLORE\x00\x01" {
		return nil, ErrFormat
	}
	length := uint64(binary.LittleEndian.Uint32(bytes[8:12]))
	if length > uint64(len(bytes)-12) {
		return nil, errors.New("truncated header")
	}
	raw, err := decompress(bytes[12:12+length], 3, 0, 0)
	if err != nil {
		return nil, err
	}
	reader := &Reader{bytes: bytes, dataStart: 12 + int(length)}
	if err := json.Unmarshal(raw, &reader.header); err != nil {
		return nil, err
	}
	if err := json.Unmarshal(raw, &reader.about); err != nil {
		return nil, err
	}
	for _, internal := range []string{"dictionary", "fields", "sections", "tables"} {
		delete(reader.about, internal)
	}
	if err := reader.prepare(); err != nil {
		return nil, err
	}
	return reader, nil
}

// About returns when the file was built, its sources and all names it uses.
func (r *Reader) About() map[string]any { return maps.Clone(r.about) }

func (r *Reader) prepare() error {
	dataSize := len(r.bytes) - r.dataStart
	for index, spec := range r.header.Sections {
		if err := spec.validate(dataSize); err != nil {
			return fmt.Errorf("section %d: %w", index, err)
		}
		firsts, err := spec.parseFirsts()
		if err != nil {
			return fmt.Errorf("section %d: %w", index, err)
		}
		r.firsts = append(r.firsts, firsts)
		r.cache = append(r.cache, make([]atomic.Pointer[block], len(spec.Offsets)-1))
	}
	r.plans = [2]plan{r.header.plan(4), r.header.plan(6)}
	for _, spec := range r.plans {
		if err := r.header.validatePlan(spec); err != nil {
			return err
		}
	}
	return nil
}

func (s section) validate(dataSize int) error {
	blocks := len(s.Offsets) - 1
	switch {
	case blocks < 0:
		return errors.New("no offsets")
	case s.Block < 1 || s.Block > maxOutput:
		return errors.New("invalid block size")
	case s.Lzma[0] > 8 || s.Lzma[1] > 4 || s.Lzma[2] > 4:
		return errors.New("invalid lzma properties")
	case s.Offsets[0] < 0 || s.Offsets[blocks] > dataSize:
		return errors.New("offsets outside the file")
	case s.Encoding != "ints" && s.Encoding != "keys" && s.Encoding != "strings":
		return errors.New("unknown encoding")
	}
	for index := 1; index <= blocks; index++ {
		if s.Offsets[index] <= s.Offsets[index-1] {
			return errors.New("offsets not increasing")
		}
	}
	return nil
}

func (s section) parseFirsts() ([]key, error) {
	if s.Encoding != "keys" {
		return nil, nil
	}
	if len(s.Firsts) != len(s.Offsets)-1 || s.Family != 4 && s.Family != 6 {
		return nil, errors.New("invalid key section")
	}
	firsts := make([]key, len(s.Firsts))
	for index, text := range s.Firsts {
		first, err := parseKey(text)
		if err != nil || index > 0 && first.less(firsts[index-1]) {
			return nil, errors.New("invalid first key")
		}
		firsts[index] = first
	}
	return firsts, nil
}

func (h *header) hasSection(index int, encoding string) bool {
	return index >= 0 && index < len(h.Sections) && h.Sections[index].Encoding == encoding
}

func (h *header) validatePlan(spec plan) error {
	for _, section := range []int{spec.spine, spec.hosts} {
		if section >= 0 && !h.hasSection(section, "keys") {
			return errors.New("key table without key section")
		}
	}
	steps := append(slices.Clone(spec.links), spec.leafNodes()...)
	for _, step := range steps {
		if !h.hasSection(step.section, "ints") ||
			step.hostSection >= 0 && !h.hasSection(step.hostSection, "ints") ||
			step.column.Kind == "string" && !h.hasSection(len(h.Sections)-1, "strings") {
			return errors.New("column without matching section")
		}
	}
	return nil
}

func parseKey(text string) (key, error) {
	number, valid := new(big.Int).SetString(text, 10)
	if !valid || number.Sign() < 0 || number.BitLen() > 128 {
		return key{}, errors.New("invalid key")
	}
	mask := new(big.Int).SetUint64(^uint64(0))
	high := new(big.Int).Rsh(number, 64)
	return key{high.Uint64(), new(big.Int).And(number, mask).Uint64()}, nil
}

func (k key) less(other key) bool {
	return k.high < other.high || k.high == other.high && k.low < other.low
}

func (h *header) plan(family int) plan {
	suffix := string(rune('0' + family))
	keys := func(name string) int {
		spec, found := h.Tables[name+suffix]
		if !found || spec.Keys == nil {
			return -1
		}
		return *spec.Keys
	}
	result := plan{spine: keys("spine"), hosts: keys("hosts")}
	nodes := map[string]int{}
	for _, spec := range h.Fields {
		if len(spec.Path) == 0 {
			continue
		}
		links, last := spec.Path[:len(spec.Path)-1], spec.Path[len(spec.Path)-1]
		parent, usable := -1, true
		for depth := range links {
			path := strings.Join(links[:depth+1], "|")
			index, known := nodes[path]
			if !known {
				step, found := h.node(links[depth], suffix, parent)
				if !found {
					usable = false
					break
				}
				index = len(result.links)
				nodes[path] = index
				result.links = append(result.links, step)
			}
			parent = index
		}
		step, found := h.node(last, suffix, parent)
		name := spec.Name
		if name == "abuse.service" {
			name = "abuse.anonymizer" // older packages need the old name in the files
		}
		field := fieldOf(reflect.TypeFor[Answer](), name)
		if usable && found && field != nil {
			result.leaves = append(result.leaves, leaf{step, field})
		}
	}
	return result
}

func (p plan) leafNodes() []node {
	nodes := make([]node, len(p.leaves))
	for index, leaf := range p.leaves {
		nodes[index] = leaf.node
	}
	return nodes
}

func fieldOf(group reflect.Type, name string) []int {
	var path []int
	for step := range strings.SplitSeq(name, ".") {
		if group.Kind() != reflect.Struct {
			return nil
		}
		fields := reflect.VisibleFields(group)
		index := slices.IndexFunc(fields, func(field reflect.StructField) bool {
			return field.Tag.Get("json") == step
		})
		if index < 0 {
			return nil
		}
		path, group = append(path, fields[index].Index...), fields[index].Type
	}
	return path
}

func (h *header) node(step, suffix string, parent int) (node, bool) {
	tableName, columnName, _ := strings.Cut(step, ".")
	isSpine := tableName == "spine"
	if isSpine {
		tableName += suffix
	}
	spec, found := h.Tables[tableName].Columns[columnName]
	if !found {
		return node{}, false
	}
	result := node{parent, spec.Section, -1, spec, nil}
	hosts := h.Tables["hosts"+suffix].Columns
	if hostColumn, found := hosts[columnName]; isSpine && found {
		result.hostSection = hostColumn.Section
	}
	result.vocabulary = h.Vocabularies[spec.Vocab+spec.Flags]
	return result, true
}

func (r *Reader) block(sectionIndex, blockIndex int, encoding string) (block, error) {
	if !r.header.hasSection(sectionIndex, encoding) {
		return block{}, errors.New("section mismatch")
	}
	spec := r.header.Sections[sectionIndex]
	if blockIndex < 0 || blockIndex >= len(spec.Offsets)-1 {
		return block{}, errors.New("row outside the section")
	}
	slot := &r.cache[sectionIndex][blockIndex]
	if cached := slot.Load(); cached != nil {
		return *cached, nil
	}
	start := r.dataStart + spec.Offsets[blockIndex]
	end := r.dataStart + spec.Offsets[blockIndex+1]
	raw, err := decompress(r.bytes[start:end], spec.Lzma[0], spec.Lzma[1], spec.Lzma[2])
	if err != nil {
		return block{}, err
	}
	var decoded block
	switch encoding {
	case "ints":
		decoded.ints, err = decodeInts(raw)
	case "keys":
		first := r.firsts[sectionIndex][blockIndex]
		decoded.keys, err = decodeKeys(raw, first, spec.Family)
	default:
		decoded.strings, err = decodeStrings(raw)
	}
	if err != nil {
		return block{}, err
	}
	slot.Store(&decoded)
	return decoded, nil
}

var errTruncated = errors.New("truncated block")

func varint(bytes []byte, position *int) (uint64, error) {
	var value uint64
	for shift := 0; shift < 64; shift += 7 {
		if *position >= len(bytes) {
			return 0, errTruncated
		}
		next := bytes[*position]
		*position++
		value |= uint64(next&0x7f) << shift
		if next < 0x80 {
			return value, nil
		}
	}
	return 0, errors.New("varint too long")
}

func unzigzag(value uint64) int64 {
	return int64(value>>1) ^ -int64(value&1)
}

func decodeInts(raw []byte) (integers, error) {
	if len(raw) == 0 {
		return integers{}, errTruncated
	}
	width, delta := int(raw[0]&0x7f), raw[0]&0x80 != 0
	if width < 1 || width > 8 || (len(raw)-1)%width != 0 {
		return integers{}, errors.New("invalid integer width")
	}
	var previous uint64
	values := make([]uint32, 0, (len(raw)-1)/width)
	for start := 1; start < len(raw); start += width {
		var padded [8]byte
		copy(padded[:], raw[start:start+width])
		value := binary.LittleEndian.Uint64(padded[:])
		if delta {
			previous += uint64(unzigzag(value))
		} else {
			previous = value
		}
		values = append(values, uint32(previous))
	}
	return pack(values), nil
}

func decodeKeys(raw []byte, first key, family int) (keys, error) {
	var found keys
	position, previous := 0, first
	for position < len(raw) {
		gap, err := varint(raw, &position)
		if err != nil {
			return keys{}, err
		}
		if family != 6 {
			previous.low += gap
			found.short = append(found.short, uint32(previous.low))
			continue
		}
		low, err := varint(raw, &position)
		if err != nil {
			return keys{}, err
		}
		if gap == 0 {
			low += previous.low
		}
		previous = key{previous.high + gap, low}
		found.long = append(found.long, previous)
	}
	return keys{slices.Clip(found.short), slices.Clip(found.long)}, nil
}

func decodeStrings(raw []byte) ([]string, error) {
	var pool []string
	var previous []byte
	for position := 0; position < len(raw); {
		shared, err := varint(raw, &position)
		if err != nil {
			return nil, err
		}
		length, err := varint(raw, &position)
		if err != nil {
			return nil, err
		}
		if shared > uint64(len(previous)) || length > uint64(len(raw)-position) {
			return nil, errTruncated
		}
		previous = append(previous[:shared], raw[position:position+int(length)]...)
		position += int(length)
		pool = append(pool, string(previous))
	}
	return pool, nil
}

func (r *Reader) find(sectionIndex int, address key, exact bool) (int, error) {
	if sectionIndex < 0 {
		return -1, nil
	}
	firsts := r.firsts[sectionIndex]
	blockIndex := sort.Search(len(firsts), func(i int) bool {
		return address.less(firsts[i])
	})
	if blockIndex == 0 {
		return -1, nil
	}
	blockIndex--
	decoded, err := r.block(sectionIndex, blockIndex, "keys")
	if err != nil {
		return -1, err
	}
	index := sort.Search(decoded.keys.length(), func(i int) bool {
		return address.less(decoded.keys.at(i))
	})
	if index == 0 || exact && decoded.keys.at(index-1) != address {
		return -1, nil
	}
	return blockIndex*r.header.Sections[sectionIndex].Block + index - 1, nil
}

func (r *Reader) integer(sectionIndex, row int) (uint64, error) {
	if row < 0 || sectionIndex < 0 || sectionIndex >= len(r.header.Sections) {
		return 0, errors.New("row outside the section")
	}
	size := r.header.Sections[sectionIndex].Block
	decoded, err := r.block(sectionIndex, row/size, "ints")
	if err != nil {
		return 0, err
	}
	if row%size >= decoded.ints.length() {
		return 0, errors.New("row outside the block")
	}
	return decoded.ints.at(row % size), nil
}

func (r *Reader) text(index uint64) (string, error) {
	last := len(r.header.Sections) - 1
	if index >= 1<<32 || last < 0 {
		return "", errors.New("string outside the pool")
	}
	size := r.header.Sections[last].Block
	decoded, err := r.block(last, int(index)/size, "strings")
	if err != nil {
		return "", err
	}
	if int(index)%size >= len(decoded.strings) {
		return "", errors.New("string outside the block")
	}
	return decoded.strings[int(index)%size], nil
}

// store writes a value into its field of an answer. A column of another type than the
// field, such as in a file of a later version, is left out.
func (r *Reader) store(target any, step node, value uint64) (err error) {
	spec := step.column
	if spec.Link != "" {
		return nil
	}
	number := float64(value)
	if spec.Kind == "signed" {
		number = float64(unzigzag(value))
	}
	if spec.Scale > 0 {
		number /= spec.Scale
	}
	switch target := target.(type) {
	case *string:
		if spec.Vocab == "" && spec.Kind == "string" {
			*target, err = r.text(value)
		} else if value < uint64(len(step.vocabulary)) {
			*target = step.vocabulary[value]
		}
	case *[]string:
		*target = flags(step.vocabulary, value)
	case **bool:
		isSet := value == 1
		*target = &isSet
	case *int64:
		*target = int64(number)
	case **int64:
		whole := int64(number)
		*target = &whole
	case **float64:
		*target = &number
	}
	return err
}

func flags(names []string, value uint64) []string {
	set := []string{}
	for bit, name := range names {
		if value>>bit&1 == 1 {
			set = append(set, name)
		}
	}
	return set
}

func addressKey(address netip.Addr) key {
	if address.Is4() {
		return key{0, uint64(binary.BigEndian.Uint32(address.AsSlice()))}
	}
	bytes := address.As16()
	return key{binary.BigEndian.Uint64(bytes[:8]), binary.BigEndian.Uint64(bytes[8:])}
}

// ErrAddress is returned for text that is not an IP address.
var ErrAddress = errors.New("invalid address")

func validPort(text string) bool {
	_, err := strconv.ParseUint(text, 10, 16)
	return err == nil
}

func parseHost(text string) netip.Addr {
	address, err := netip.ParseAddr(text)
	if err != nil {
		return netip.Addr{}
	}
	return address.WithZone("").Unmap()
}

func parseBracketed(text string) netip.Addr {
	host, rest, found := strings.Cut(text[1:], "]")
	address := parseHost(host)
	if !found || !strings.Contains(host, ":") {
		return netip.Addr{}
	}
	if rest != "" && (rest[0] != ':' || !validPort(rest[1:])) {
		return netip.Addr{}
	}
	return address
}

func parseAddress(text string) netip.Addr {
	text = strings.TrimSpace(text)
	if strings.HasPrefix(text, "[") {
		return parseBracketed(text)
	}
	if strings.Count(text, ":") != 1 {
		return parseHost(text)
	}
	host, port, _ := strings.Cut(text, ":")
	if !validPort(port) {
		return netip.Addr{}
	}
	return parseHost(host)
}

// Lookup returns all that is known about an address except its reverse names. What is
// not known is nil, zero or empty.
func (r *Reader) Lookup(text string) (Answer, error) {
	return r.LookupAddr(parseAddress(text))
}

// LookupAddr does the same as [Reader.Lookup] for an address that is parsed already.
func (r *Reader) LookupAddr(address netip.Addr) (Answer, error) {
	var answer Answer
	if !address.IsValid() {
		return answer, ErrAddress
	}
	address = address.WithZone("").Unmap()
	spec := r.plans[0]
	if address.Is6() {
		spec = r.plans[1]
	}
	target := addressKey(address)
	spine, err := r.find(spec.spine, target, false)
	if err != nil {
		return answer, err
	}
	host, err := r.find(spec.hosts, target, true)
	if err != nil {
		return answer, err
	}
	read := func(step node, rows []int) (uint64, bool, error) {
		row, hostRow := spine, host
		if step.parent >= 0 {
			row, hostRow = rows[step.parent], -1
		}
		section := step.section
		if step.hostSection >= 0 && hostRow >= 0 {
			row, section = hostRow, step.hostSection
		}
		if row < 0 {
			return 0, false, nil
		}
		value, err := r.integer(section, row)
		return value - 1, value > 0, err
	}
	rows := make([]int, 0, len(spec.links))
	for _, step := range spec.links {
		value, found, err := read(step, rows)
		if err != nil {
			return answer, err
		}
		rows = append(rows, pick(found, int(value), -1))
	}
	fields := reflect.ValueOf(&answer).Elem()
	for _, step := range spec.leaves {
		value, found, err := read(step.node, rows)
		if err != nil {
			return answer, err
		}
		if !found {
			continue
		}
		target := fields.FieldByIndex(step.field).Addr().Interface()
		if err := r.store(target, step.node, value); err != nil {
			return answer, err
		}
	}
	answer.Special = specialOf(address)
	answer.AddressRisk = answer.Abuse.Risk
	answer.NetworkRisk = answer.Network.Risk
	return answer, nil
}
