package atomdb

/*
#include "bridge.h"
*/
import "C"
import (
	"errors"
	"runtime"
	"unsafe"
)

// PqOwnerKeyPair contains caller-managed owner credentials. Store private
// bytes only under independent trusted custody; Close clears this buffer.
type PqOwnerKeyPair struct {
	PublicKey  []byte
	PrivateKey []byte
}

func (k *PqOwnerKeyPair) Close() {
	if k != nil {
		clear(k.PrivateKey)
	}
}

// PqOwnerCapability returns the capability bitmask of the linked native engine.
func PqOwnerCapability() uint32       { return uint32(C.atomdb_pq_owner_capability()) }
func PqCompressionCapability() uint32 { return uint32(C.atomdb_pq_compression_capability()) }
func bytesPtr(b []byte) *C.uint8_t {
	if len(b) == 0 {
		return nil
	}
	return (*C.uint8_t)(unsafe.Pointer(&b[0]))
}
func GeneratePqOwner() (*PqOwnerKeyPair, error) {
	runtime.LockOSThread()
	defer runtime.UnlockOSThread()
	if PqOwnerCapability()&2 == 0 {
		return nil, errors.New("mandatory PQ owner capability unavailable")
	}
	k := &PqOwnerKeyPair{make([]byte, C.ATOMDB_PQ_PUBLIC_KEY_BYTES), make([]byte, C.ATOMDB_PQ_PRIVATE_KEY_BYTES)}
	if err := nativeError(C.atomdb_pq_owner_keypair(bytesPtr(k.PublicKey), C.size_t(len(k.PublicKey)), bytesPtr(k.PrivateKey), C.size_t(len(k.PrivateKey)))); err != nil {
		k.Close()
		return nil, err
	}
	return k, nil
}
func CreatePqOnly(path string, ownerPublic []byte) (*DB, error) {
	return createPqOnly(path, ownerPublic, 1)
}

// CreatePqOnlyCompressed creates a new no-clobber adaptive-compression PQ database.
func CreatePqOnlyCompressed(path string, ownerPublic []byte) (*DB, error) {
	if PqCompressionCapability() != 1 {
		return nil, errors.New("adaptive relational compression unavailable")
	}
	return createPqOnly(path, ownerPublic, 2)
}
func createPqOnly(path string, ownerPublic []byte, mode C.uint32_t) (*DB, error) {
	if len(path) == 0 || len(path) > 32768 || len(ownerPublic) != C.ATOMDB_PQ_PUBLIC_KEY_BYTES {
		return nil, errors.New("invalid path or PQ public key")
	}
	runtime.LockOSThread()
	defer runtime.UnlockOSThread()
	if PqOwnerCapability()&2 == 0 {
		return nil, errors.New("mandatory PQ owner capability unavailable")
	}
	p := []byte(path)
	var h C.atomdb_handle
	if err := nativeError(C.atomdb_pq_only_create(bytesPtr(p), C.size_t(len(p)), mode, 0, bytesPtr(ownerPublic), C.size_t(len(ownerPublic)), &h)); err != nil {
		return nil, err
	}
	return &DB{h: h}, nil
}

// OpenPqOnly rejects all fallback; an independently retained exact anchor
// from the latest durable state is mandatory.
func OpenPqOnly(path string, owner *PqOwnerKeyPair, anchor []byte) (*DB, error) {
	if len(path) == 0 || len(path) > 32768 || owner == nil || len(owner.PublicKey) != C.ATOMDB_PQ_PUBLIC_KEY_BYTES || len(owner.PrivateKey) != C.ATOMDB_PQ_PRIVATE_KEY_BYTES || len(anchor) != C.ATOMDB_ROLLBACK_ANCHOR_BYTES {
		return nil, errors.New("invalid PQ owner/anchor/path")
	}
	runtime.LockOSThread()
	defer runtime.UnlockOSThread()
	if PqOwnerCapability()&2 == 0 {
		return nil, errors.New("mandatory PQ owner capability unavailable")
	}
	p := []byte(path)
	var h C.atomdb_handle
	if err := nativeError(C.atomdb_pq_only_open_anchored(bytesPtr(p), C.size_t(len(p)), 1, bytesPtr(owner.PublicKey), C.size_t(len(owner.PublicKey)), bytesPtr(owner.PrivateKey), C.size_t(len(owner.PrivateKey)), bytesPtr(anchor), C.size_t(len(anchor)), &h)); err != nil {
		return nil, err
	}
	return &DB{h: h}, nil
}
func (d *DB) localHandleLock() error {
	if !d.mu.TryLock() {
		return &Error{int32(C.ATOMDB_BUSY), "database operation in progress"}
	}
	if d.h == 0 || d.remote {
		d.mu.Unlock()
		return errors.New("local open database required")
	}
	return nil
}
func (d *DB) NativeGeneration() (uint64, error) {
	if err := d.localHandleLock(); err != nil {
		return 0, err
	}
	defer d.mu.Unlock()
	runtime.LockOSThread()
	defer runtime.UnlockOSThread()
	var g C.uint64_t
	err := nativeError(C.atomdb_relational_generation(d.h, &g))
	return uint64(g), err
}
func (d *DB) CaptureRollbackAnchor() ([]byte, error) {
	if err := d.localHandleLock(); err != nil {
		return nil, err
	}
	defer d.mu.Unlock()
	runtime.LockOSThread()
	defer runtime.UnlockOSThread()
	a := make([]byte, C.ATOMDB_ROLLBACK_ANCHOR_BYTES)
	if err := nativeError(C.atomdb_capture_rollback_anchor(d.h, bytesPtr(a), C.size_t(len(a)))); err != nil {
		return nil, err
	}
	return a, nil
}

// RotatePqOwner changes the owner wrapper, not the current DEK.
func (d *DB) RotatePqOwner(public []byte) (uint64, error) {
	if len(public) != C.ATOMDB_PQ_PUBLIC_KEY_BYTES {
		return 0, errors.New("invalid PQ public key")
	}
	if err := d.localHandleLock(); err != nil {
		return 0, err
	}
	defer d.mu.Unlock()
	runtime.LockOSThread()
	defer runtime.UnlockOSThread()
	var g C.uint64_t
	err := nativeError(C.atomdb_pq_only_rotate(d.h, bytesPtr(public), C.size_t(len(public)), &g))
	return uint64(g), err
}

// FreshPqCopy creates and verifies a new owner-only DEK and identity, no source
// mutation or destination overwrite. Store the returned anchor independently.
func (d *DB) FreshPqCopy(path string, owner *PqOwnerKeyPair) ([]byte, error) {
	if len(path) == 0 || len(path) > 32768 || owner == nil || len(owner.PublicKey) != C.ATOMDB_PQ_PUBLIC_KEY_BYTES || len(owner.PrivateKey) != C.ATOMDB_PQ_PRIVATE_KEY_BYTES {
		return nil, errors.New("invalid PQ copy destination/owner")
	}
	if err := d.localHandleLock(); err != nil {
		return nil, err
	}
	defer d.mu.Unlock()
	runtime.LockOSThread()
	defer runtime.UnlockOSThread()
	p := []byte(path)
	a := make([]byte, C.ATOMDB_ROLLBACK_ANCHOR_BYTES)
	if err := nativeError(C.atomdb_pq_fresh_copy(d.h, bytesPtr(p), C.size_t(len(p)), bytesPtr(owner.PublicKey), C.size_t(len(owner.PublicKey)), bytesPtr(owner.PrivateKey), C.size_t(len(owner.PrivateKey)), bytesPtr(a), C.size_t(len(a)))); err != nil {
		return nil, err
	}
	return a, nil
}
