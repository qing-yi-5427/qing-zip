#include <windows.h>
#include <psapi.h>
#include <objidl.h>
#include <propidl.h>
#include <propvarutil.h>
#include <oleauto.h>
#include "Common/MyInitGuid.h" // Exactly one TU defines the official interface IIDs.
#include "7zip/Archive/IArchive.h"
#include "7zip/IStream.h"
#include "7zip/IPassword.h"
#include "7zip/ICoder.h"
#include "7zip/PropID.h"
#include "bridge_contract.h"
#include <algorithm>
#include <array>
#include <atomic>
#include <cstring>
#include <cwchar>
#include <limits>
#include <memory>
#include <mutex>
#include <string>
#include <string_view>
#include <thread>
#include <utility>
#include <vector>

static_assert(sizeof(QzSelectedTime) == 16);
static_assert(sizeof(QzSelectedItem) == 96 && offsetof(QzSelectedItem, encrypted) == 44 && offsetof(QzSelectedItem, ctime) == 48);
static_assert(sizeof(QzSelectedVolume) == 24);
static_assert(sizeof(QzSelectedHost) == 88 && offsetof(QzSelectedHost, trace) == 80);
static_assert(sizeof(QzSelectedRequest) == 40);
static_assert(sizeof(QzSelectedReceipt) == 240 && offsetof(QzSelectedReceipt, reason) == 48);

// MSVC embeds a path-dependent discriminator for anonymous types in RTTI.
// Keep bridge type identities stable across independent source checkouts.
namespace qzip_nana_bridge {
constexpr uint32_t NONE = UINT32_MAX;
constexpr uint32_t MAX_VOLUMES = 1024, MAX_ITEMS = 100000;
constexpr uint64_t MAX_MANIFEST_UNITS = 8ull * 1024 * 1024;
struct Failure { HRESULT hr; const char *reason; };
struct UnsupportedLayout { const char *reason; };
[[noreturn]] void fail(const char *reason, HRESULT hr = E_FAIL) { throw Failure{hr, reason}; }
void exact(HRESULT hr, const char *reason) { if (hr != S_OK) fail(reason, hr); }
template<class F> HRESULT boundary(F &&f) noexcept {
  try { return f(); } catch (const Failure &e) { return FAILED(e.hr) ? e.hr : E_FAIL; }
  catch (const std::bad_alloc &) { return E_OUTOFMEMORY; } catch (...) { return E_FAIL; }
}
template<class T> class Ref {
  T *p_ = nullptr;
public:
  Ref() = default;
  explicit Ref(T *p) : p_(p) {}
  ~Ref() { if (p_) p_->Release(); }
  Ref(const Ref &) = delete; Ref &operator=(const Ref &) = delete;
  T *get() const { return p_; }
  T *operator->() const { return p_; }
  T **put() { if (p_) p_->Release(); p_ = nullptr; return &p_; }
};
struct Variant {
  PROPVARIANT v{};
  Variant() { PropVariantInit(&v); }
  ~Variant() { PropVariantClear(&v); }
  Variant(const Variant &) = delete;
};
uint64_t number(const PROPVARIANT &v, bool absent = false) {
  if (v.vt == VT_UI8) return v.uhVal.QuadPart;
  if (v.vt == VT_UI4) return v.ulVal;
  if (v.vt == VT_EMPTY && absent) return 0;
  fail("unexpected numeric property type");
}
bool boolean(const PROPVARIANT &v, bool absent = true) {
  if (v.vt == VT_EMPTY && absent) return false;
  if (v.vt != VT_BOOL || (v.boolVal != VARIANT_TRUE && v.boolVal != VARIANT_FALSE))
    fail("unexpected boolean property type");
  return v.boolVal == VARIANT_TRUE;
}
std::wstring text(const PROPVARIANT &v, bool absent = false) {
  if (v.vt == VT_EMPTY && absent) return {};
  if (v.vt != VT_BSTR) fail("unexpected string property type");
  const UINT n = SysStringLen(v.bstrVal);
  if (n > 32767 || (n && !v.bstrVal)) fail("oversized string property");
  std::wstring s(v.bstrVal ? v.bstrVal : L"", n);
  if (s.find(L'\0') != std::wstring::npos) fail("embedded NUL in property");
  return s;
}
QzSelectedTime time_value(const PROPVARIANT &v) {
  QzSelectedTime t{};
  if (v.vt == VT_EMPTY) return t;
  if (v.vt != VT_FILETIME) fail("unexpected time property type");
  t.present = 1;
  t.filetime_100ns = (uint64_t(v.filetime.dwHighDateTime) << 32) | v.filetime.dwLowDateTime;
  t.precision = v.wReserved1;
  // Old handlers reserve garbage here when precision is not8/9 fractional digits.
  t.sub100ns = (v.wReserved1 == 24 || v.wReserved1 == 25 || v.wReserved1 == 3)
      ? v.wReserved2 : 0;
  if (t.sub100ns >= 100) fail("invalid sub-FILETIME precision");
  return t;
}
struct Item { std::wstring name; QzSelectedItem value{}; };

struct OperationStatus {
  const QzSelectedHost host; // Snapshot function table; context lifetime is host-owned.
  std::atomic<HRESULT> first_error{S_OK};
  const std::wstring_view password; // Borrowed from the isolated worker until Close.
  OperationStatus(const QzSelectedHost &h, std::wstring_view p) : host(h), password(p) {}
  HRESULT provide_password(BSTR *out) noexcept {
    if (!out) return finish(E_POINTER);
    *out = nullptr;
    if (auto hr = check(); hr != S_OK) return hr;
    if (password.empty()) return finish(E_ACCESSDENIED);
    // Official COM contract transfers ownership of this BSTR to the codec.
    *out = SysAllocStringLen(password.data(), static_cast<UINT>(password.size()));
    return *out ? S_OK : finish(E_OUTOFMEMORY);
  }
  HRESULT finish(HRESULT hr) noexcept {
    if (hr != S_OK) {
      HRESULT expected = S_OK;
      first_error.compare_exchange_strong(expected, FAILED(hr) ? hr : E_FAIL);
    }
    return hr == S_OK ? S_OK : FAILED(hr) ? hr : E_FAIL;
  }
  HRESULT check() noexcept {
    if (host.cancelled(host.context)) finish(E_ABORT);
    return first_error.load();
  }
  template<class F> HRESULT call(F &&f) noexcept { return finish(boundary(std::forward<F>(f))); }
  HRESULT observe(uint32_t event, uint32_t index = UINT32_MAX, int32_t mode = 0,
                  int32_t result = 0, uint64_t value = 0) noexcept {
    return finish(host.trace(host.context, event, index, mode, result, value));
  }
  // QueryInterface(E_NOINTERFACE) is ordinary capability probing, not an I/O
  // error. The sole other non-error exception is the predetermined volume EOF.
};

struct Shared {
  const std::shared_ptr<OperationStatus> operation;
  const QzSelectedHost &host;
  std::vector<Item> items;
  std::vector<uint8_t> selected, gotten, prepared, done;
  std::vector<uint64_t> bytes;
  std::mutex ledger;
  std::atomic<uint64_t> decoded{0}, selected_bytes{0}, total{0};
  std::atomic<uint32_t> item_errors{0}, block_errors{0}, streams_open{0};
  bool reuse = false, direct = false, solid = false, zip_bzip2 = false;
  explicit Shared(std::shared_ptr<OperationStatus> s) : operation(std::move(s)), host(operation->host) {}
  HRESULT check() const { return operation->check(); }
  void record(HRESULT hr) noexcept { operation->finish(hr); }
  void count(uint32_t index, uint32_t n) {
    std::lock_guard<std::mutex> lock(ledger);
    if (index >= bytes.size() || bytes[index] > items[index].value.size ||
        n > items[index].value.size - bytes[index]) fail("output length exceeded");
    bytes[index] += n;
    decoded.fetch_add(n);
    if (selected[index]) selected_bytes.fetch_add(n);
  }
};

class VolumeStream final : public IInStream {
  std::atomic<ULONG> refs_{1};
  const std::shared_ptr<OperationStatus> operation_;
  const QzSelectedHost &host_;
  uint32_t index_; uint64_t length_, position_ = 0;
  std::mutex cursor_;
public:
  VolumeStream(std::shared_ptr<OperationStatus> s, uint32_t i, uint64_t n)
      : operation_(std::move(s)), host_(operation_->host), index_(i), length_(n) {}
  HRESULT STDMETHODCALLTYPE QueryInterface(REFIID iid, void **p) noexcept override {
    if (!p) return E_POINTER; *p = nullptr;
    if (iid == IID_IUnknown || iid == IID_ISequentialInStream || iid == IID_IInStream)
      *p = static_cast<IInStream *>(this);
    else return E_NOINTERFACE;
    AddRef(); return S_OK;
  }
  ULONG STDMETHODCALLTYPE AddRef() noexcept override { return ++refs_; }
  ULONG STDMETHODCALLTYPE Release() noexcept override { auto n = --refs_; if (!n) delete this; return n; }
  HRESULT STDMETHODCALLTYPE Read(void *data, UInt32 size, UInt32 *processed) noexcept override {
    if (processed) *processed = 0;
    return operation_->call([&]() -> HRESULT {
      exact(operation_->check(), "source operation failed or cancelled");
      if (size && !data) return E_POINTER;
      std::lock_guard<std::mutex> lock(cursor_);
      if (!size || position_ >= length_) return S_OK;
      uint32_t want = uint32_t(std::min<uint64_t>(size, length_ - position_)), got = 0;
      HRESULT hr = host_.read_volume_at(host_.context, index_, position_, data, want, &got);
      exact(operation_->observe(10, index_, 0, hr, got), "trace failure");
      if (got > want) return E_FAIL;
      position_ += got; if (processed) *processed = got;
      if (hr == S_OK && !got) return E_FAIL; // Premature EOF within captured length.
      return hr;
    });
  }
  HRESULT STDMETHODCALLTYPE Seek(Int64 offset, UInt32 origin, UInt64 *position) noexcept override {
    return operation_->call([&]() -> HRESULT {
      exact(operation_->check(), "source operation failed or cancelled");
      std::lock_guard<std::mutex> lock(cursor_);
      uint64_t base = origin == FILE_BEGIN ? 0 : origin == FILE_CURRENT ? position_ : length_;
      if (origin > FILE_END) return STG_E_INVALIDFUNCTION;
      if (offset < 0) {
        uint64_t distance = uint64_t(-(offset + 1)) + 1;
        if (distance > base) return HRESULT_FROM_WIN32(ERROR_NEGATIVE_SEEK);
        position_ = base - distance;
      } else {
        if (uint64_t(offset) > UINT64_MAX - base) return STG_E_INVALIDFUNCTION;
        position_ = base + uint64_t(offset);
      }
      if (position) *position = position_;
      exact(operation_->observe(11, index_, int32_t(origin), 0, position_), "trace failure");
      return S_OK;
    });
  }
};

std::wstring numbered(const std::wstring &prefix, uint32_t n) {
  std::wstring digits = std::to_wstring(n);
  if (digits.size() < 3) digits.insert(0, 3 - digits.size(), L'0');
  return prefix + digits;
}
struct VolumeMap {
  const std::shared_ptr<OperationStatus> operation;
  std::vector<std::wstring> names;
  std::vector<uint64_t> sizes;
  std::wstring terminal;
  uint64_t total = 0;
  // RAR discovers its own volume naming convention. The callback may open
  // only siblings pre-approved and pinned by the parent.
  VolumeMap(const QzSelectedVolume *volumes, uint32_t count, std::shared_ptr<OperationStatus> s)
      : operation(std::move(s)) {
    if (!count || count > MAX_VOLUMES) fail("invalid captured RAR volume count");
    for (uint32_t i = 0; i < count; ++i) {
      const auto &v = volumes[i];
      if (!v.approved_leaf || !v.leaf_units || v.leaf_units > 32767 ||
          !v.fixed_size || v.fixed_size > INT64_MAX || v.fixed_size > UINT64_MAX - total)
        fail("invalid captured RAR volume");
      std::wstring name(v.approved_leaf, v.leaf_units);
      if (name == L"." || name == L".." || name.find_first_of(L"\\/:\0", 0, 4) != name.npos)
        fail("invalid captured RAR volume name");
      for (const auto &previous : names)
        if (CompareStringOrdinal(previous.c_str(), -1, name.c_str(), -1, TRUE) == CSTR_EQUAL)
          fail("ambiguous RAR volume name");
      names.push_back(std::move(name)); sizes.push_back(v.fixed_size); total += v.fixed_size;
    }
  }
  VolumeMap(const QzSelectedRequest &r, std::shared_ptr<OperationStatus> s) : operation(std::move(s)) {
    if (!r.volumes || !r.volume_count || r.volume_count > MAX_VOLUMES)
      fail("invalid captured volume count");
    if (r.reserved) {
      if (r.reserved > 2 || r.volume_count != 1 || !r.volumes[0].fixed_size ||
          r.volumes[0].fixed_size > INT64_MAX) fail("invalid single archive source");
      names.push_back(r.reserved == 1 ? L"input.7z" : L"input.zip");
      sizes.push_back(r.volumes[0].fixed_size); total = sizes[0]; return;
    }
    const auto &v0 = r.volumes[0];
    if (!v0.approved_leaf || !v0.leaf_units || v0.leaf_units > 32767)
      fail("invalid first volume name");
    std::wstring first(v0.approved_leaf, v0.leaf_units);
    if (first.size() <= 7 || CompareStringOrdinal(first.data() + first.size() - 7, 7, L".7z.001", 7, TRUE) != CSTR_EQUAL)
      fail("noncanonical first volume name");
    std::wstring prefix = first.substr(0, first.size() - 3);
    for (uint32_t i = 0; i < r.volume_count; ++i) {
      const auto &v = r.volumes[i];
      if (!v.approved_leaf || !v.leaf_units || v.leaf_units > 32767 || !v.fixed_size ||
          v.fixed_size > UINT64_MAX - total) fail("invalid captured volume");
      std::wstring leaf(v.approved_leaf, v.leaf_units);
      if (leaf.find_first_of(L"\\/:\0", 0, 4) != std::wstring::npos ||
          leaf != numbered(prefix, i + 1)) fail("volume names are not canonical contiguous leaves");
      names.push_back(leaf); sizes.push_back(v.fixed_size); total += v.fixed_size;
    }
    terminal = numbered(prefix, r.volume_count + 1);
  }
};

class OpenCallback final : public IArchiveOpenCallback, public IArchiveOpenVolumeCallback, public ICryptoGetTextPassword {
  std::atomic<ULONG> refs_{1};
  const VolumeMap &map_; bool volume_requests_; bool detect_password_; bool rar_;
public:
  OpenCallback(const VolumeMap &m, bool allow, bool detect_password = false, bool rar = false)
      : map_(m), volume_requests_(allow), detect_password_(detect_password), rar_(rar) {}
  HRESULT STDMETHODCALLTYPE QueryInterface(REFIID iid, void **p) noexcept override {
    if (!p) return E_POINTER; *p = nullptr;
    if (iid == IID_IUnknown || iid == IID_IArchiveOpenCallback)
      *p = static_cast<IArchiveOpenCallback *>(this);
    else if (iid == IID_IArchiveOpenVolumeCallback)
      *p = static_cast<IArchiveOpenVolumeCallback *>(this);
    else if (iid == IID_ICryptoGetTextPassword && (!volume_requests_ || rar_) && (detect_password_ || !map_.operation->password.empty()))
      *p = static_cast<ICryptoGetTextPassword *>(this);
    else return E_NOINTERFACE;
    AddRef(); return S_OK;
  }
  ULONG STDMETHODCALLTYPE AddRef() noexcept override { return ++refs_; }
  ULONG STDMETHODCALLTYPE Release() noexcept override { auto n = --refs_; if (!n) delete this; return n; }
  HRESULT STDMETHODCALLTYPE CryptoGetTextPassword(BSTR *out) noexcept override {
    auto hr = map_.operation->observe(QZ_TRACE_ENCRYPTED_HEADER); // Inner 7z requests its encrypted header.
    return hr == S_OK ? map_.operation->provide_password(out) : hr;
  }
  HRESULT STDMETHODCALLTYPE SetTotal(const UInt64 *, const UInt64 *) noexcept override {
    return map_.operation->check();
  }
  HRESULT STDMETHODCALLTYPE SetCompleted(const UInt64 *, const UInt64 *) noexcept override {
    return map_.operation->check();
  }
  HRESULT STDMETHODCALLTYPE GetProperty(PROPID id, PROPVARIANT *v) noexcept override {
    if (!v) return map_.operation->finish(E_POINTER);
    PropVariantInit(v);
    return map_.operation->call([&]() -> HRESULT {
      exact(map_.operation->check(), "source operation failed or cancelled");
      if (id == kpidName) {
        v->bstrVal = SysAllocStringLen(map_.names[0].data(), UINT(map_.names[0].size()));
        if (!v->bstrVal) return E_OUTOFMEMORY; v->vt = VT_BSTR;
      } else if (id == kpidSize) {
        v->vt = VT_UI8; v->uhVal.QuadPart = map_.sizes[0];
      } else if (id == kpidIsDir) { v->vt = VT_BOOL; v->boolVal = VARIANT_FALSE; }
      return S_OK;
    });
  }
  HRESULT STDMETHODCALLTYPE GetStream(const wchar_t *name, IInStream **out) noexcept override {
    if (!out) return map_.operation->finish(E_POINTER); *out = nullptr;
    bool predetermined_eof = false;
    HRESULT hr = boundary([&]() -> HRESULT {
      exact(map_.operation->check(), "source operation failed or cancelled");
      if (!volume_requests_ || !name) return E_FAIL;
      size_t n = wcsnlen_s(name, 32768);
      if (!n || n == 32768) return E_FAIL;
      std::wstring leaf(name, n);
      if (leaf == map_.terminal) {
        exact(map_.operation->observe(12, UINT32_MAX, 1, S_FALSE), "trace failure");
        predetermined_eof = true; return S_FALSE;
      }
      auto i = std::find_if(map_.names.begin(), map_.names.end(), [&](const std::wstring &name) {
        return rar_ ? CompareStringOrdinal(name.c_str(), -1, leaf.c_str(), -1, TRUE) == CSTR_EQUAL
                    : name == leaf;
      });
      if (rar_ && i == map_.names.end()) {
        // The official handler reports the missing name when it needs the volume.
        predetermined_eof = true; return S_FALSE;
      }
      if (i == map_.names.end()) return E_FAIL;
      uint32_t index = uint32_t(i - map_.names.begin());
      exact(map_.operation->observe(12, index), "trace failure");
      *out = new VolumeStream(map_.operation, index, map_.sizes[index]);
      return S_OK;
    });
    if (hr == S_FALSE && predetermined_eof) return S_FALSE; // Frozen EOF, never lookup.
    return map_.operation->finish(hr);
  }
};

class OutputStream final : public ISequentialOutStream {
  std::atomic<ULONG> refs_{1};
  std::shared_ptr<Shared> state_; uint32_t index_; uint64_t token_; bool disk_;
public:
  OutputStream(std::shared_ptr<Shared> s, uint32_t i, uint64_t token, bool disk)
      : state_(std::move(s)), index_(i), token_(token), disk_(disk) { ++state_->streams_open; }
  ~OutputStream() {
    if (disk_) state_->record(state_->host.close_private_output(state_->host.context, token_));
    --state_->streams_open;
  }
  HRESULT STDMETHODCALLTYPE QueryInterface(REFIID iid, void **p) noexcept override {
    if (!p) return E_POINTER; *p = nullptr;
    if (iid != IID_IUnknown && iid != IID_ISequentialOutStream) return E_NOINTERFACE;
    *p = static_cast<ISequentialOutStream *>(this); AddRef(); return S_OK;
  }
  ULONG STDMETHODCALLTYPE AddRef() noexcept override { return ++refs_; }
  ULONG STDMETHODCALLTYPE Release() noexcept override { auto n = --refs_; if (!n) delete this; return n; }
  HRESULT STDMETHODCALLTYPE Write(const void *data, UInt32 size, UInt32 *processed) noexcept override {
    if (processed) *processed = 0;
    HRESULT hr = boundary([&]() -> HRESULT {
      exact(state_->check(), "cancelled");
      exact(state_->operation->observe(24, index_, disk_ ? 1 : 0, 0, size), "trace failure");
      if (size && !data) return E_POINTER;
      {
        std::lock_guard<std::mutex> lock(state_->ledger);
        if (size > state_->items[index_].value.size - state_->bytes[index_]) return E_FAIL;
      }
      uint32_t wrote = size;
      HRESULT result = S_OK;
      if (disk_) {
        wrote = 0;
        result = state_->host.write_private_output(state_->host.context, token_, data, size, &wrote);
      }
      if (wrote > size || (size && !wrote && result == S_OK)) return E_FAIL;
      state_->count(index_, wrote);
      if (state_->direct && wrote)
        state_->host.progress(state_->host.context, state_->decoded.load(), state_->total.load());
      if (processed) *processed = wrote;
      return result;
    });
    state_->record(hr); return hr;
  }
};

class ExtractCallback final : public IArchiveExtractCallback, public IArchiveExtractCallbackMessage2, public ICryptoGetTextPassword {
  std::atomic<ULONG> refs_{1};
  std::shared_ptr<Shared> state_;
  // Each handler owns its callback sequence. Item ownership, byte accounting
  // and sticky errors still belong to the one full-archive ledger.
  uint32_t current_ = NONE;
  const std::vector<UInt32> subset_;
  uint64_t expected_ = 0;
public:
  explicit ExtractCallback(std::shared_ptr<Shared> s, std::vector<UInt32> subset = {})
      : state_(std::move(s)), subset_(std::move(subset)) {
    if (subset_.empty()) expected_ = state_->total.load();
    else for (auto i : subset_) expected_ += state_->items[i].value.size;
  }
  void extract_subset(IInArchive *archive) {
    if (subset_.empty()) fail("empty decoder partition");
    exact(archive->Extract(subset_.data(), UInt32(subset_.size()), 0, this), "partition extraction failed");
    std::lock_guard<std::mutex> lock(state_->ledger);
    if (current_ != NONE) fail("unfinished decoder partition");
    for (auto i : subset_)
      if (!state_->done[i] || state_->bytes[i] != state_->items[i].value.size)
        fail("incomplete decoder partition");
  }
  bool idle() const { return current_ == NONE; }
  HRESULT STDMETHODCALLTYPE QueryInterface(REFIID iid, void **p) noexcept override {
    if (!p) return E_POINTER; *p = nullptr;
    if (iid == IID_IUnknown || iid == IID_IProgress || iid == IID_IArchiveExtractCallback)
      *p = static_cast<IArchiveExtractCallback *>(this);
    else if (iid == IID_IArchiveExtractCallbackMessage2)
      *p = static_cast<IArchiveExtractCallbackMessage2 *>(this);
    else if (iid == IID_ICryptoGetTextPassword && !state_->operation->password.empty())
      *p = static_cast<ICryptoGetTextPassword *>(this);
    else return E_NOINTERFACE;
    AddRef(); return S_OK;
  }
  ULONG STDMETHODCALLTYPE AddRef() noexcept override { return ++refs_; }
  ULONG STDMETHODCALLTYPE Release() noexcept override { auto n = --refs_; if (!n) delete this; return n; }
  HRESULT STDMETHODCALLTYPE CryptoGetTextPassword(BSTR *out) noexcept override {
    return state_->operation->provide_password(out);
  }
  HRESULT STDMETHODCALLTYPE SetTotal(UInt64 total) noexcept override {
    if (state_->reuse ? total > expected_ : total != expected_) { state_->record(E_FAIL); return E_FAIL; }
    return state_->check();
  }
  HRESULT STDMETHODCALLTYPE SetCompleted(const UInt64 *) noexcept override {
    state_->host.progress(state_->host.context, state_->decoded.load(), state_->total.load());
    return state_->check();
  }
  HRESULT STDMETHODCALLTYPE GetStream(UInt32 index, ISequentialOutStream **out, Int32 mode) noexcept override {
    if (!out) { state_->record(E_POINTER); return E_POINTER; } *out = nullptr;
    HRESULT hr = boundary([&]() -> HRESULT {
      exact(state_->check(), "cancelled");
      exact(state_->operation->observe(20, index, mode), "trace failure");
      {
        std::lock_guard<std::mutex> lock(state_->ledger);
        if (index >= state_->items.size() || (mode != NArchive::NExtract::NAskMode::kExtract && !(state_->reuse && mode==NArchive::NExtract::NAskMode::kSkip && !state_->selected[index])) ||
            current_ != NONE || state_->gotten[index] ||
            (!subset_.empty() && !std::binary_search(subset_.begin(), subset_.end(), index))) return E_FAIL;
        state_->gotten[index] = 1; current_ = index;
      }
      if (state_->items[index].value.is_dir || (state_->reuse && mode==NArchive::NExtract::NAskMode::kSkip)) return S_OK;
      bool disk = state_->selected[index] != 0;
      uint64_t token = 0;
      // Allocate before opening a host file, so allocation failure cannot leak a token.
      auto stream = std::unique_ptr<OutputStream>(new OutputStream(state_, index, token, false));
      if (disk) {
        exact(state_->host.open_private_output(state_->host.context, index, &token), "private output open");
        // Replacing the discard object closes no file. If construction fails, close token.
        try { stream.reset(new OutputStream(state_, index, token, true)); }
        catch (...) { state_->record(state_->host.close_private_output(state_->host.context, token)); throw; }
      }
      *out = stream.release(); // Non-null for EVERY ordinary file, including empty.
      return S_OK;
    });
    state_->record(hr); return hr;
  }
  HRESULT STDMETHODCALLTYPE PrepareOperation(Int32 mode) noexcept override {
    HRESULT hr = boundary([&]() -> HRESULT {
      exact(state_->check(), "cancelled");
      std::lock_guard<std::mutex> lock(state_->ledger);
      uint32_t i = current_;
      exact(state_->operation->observe(21, i, mode), "trace failure");
      if (i == NONE || state_->prepared[i] || (mode != NArchive::NExtract::NAskMode::kExtract && !(state_->reuse && mode==NArchive::NExtract::NAskMode::kSkip && !state_->selected[i]))) return E_FAIL;
      state_->prepared[i] = 1; return S_OK;
    });
    state_->record(hr); return hr;
  }
  HRESULT STDMETHODCALLTYPE SetOperationResult(Int32 result) noexcept override {
    HRESULT hr = boundary([&]() -> HRESULT {
      std::lock_guard<std::mutex> lock(state_->ledger);
      uint32_t i = current_;
      if (i == NONE || !state_->prepared[i] || state_->done[i]) return E_FAIL;
      if (result != NArchive::NExtract::NOperationResult::kOK) {
        exact(state_->operation->observe(22, i, 0, result), "trace failure");
        ++state_->item_errors; return E_FAIL;
      }
      if ((!state_->reuse || state_->selected[i]) && state_->bytes[i] != state_->items[i].value.size) return E_FAIL;
      exact(state_->operation->observe(22, i, 0, result), "trace failure");
      state_->done[i] = 1; current_ = NONE;
      return state_->check();
    });
    state_->record(hr); return hr;
  }
  HRESULT STDMETHODCALLTYPE ReportExtractResult(UInt32 type, UInt32 index, Int32 result) noexcept override {
    HRESULT trace = state_->operation->observe(23, index, int32_t(type), result);
    if (trace != S_OK) return trace;
    if (type > NArchive::NEventIndexType::kOutArcIndex ||
        ((type == NArchive::NEventIndexType::kInArcIndex || type == NArchive::NEventIndexType::kOutArcIndex)
         && index >= state_->items.size()) || result != NArchive::NExtract::NOperationResult::kOK) {
      ++state_->block_errors; state_->record(E_FAIL); return E_FAIL;
    }
    return state_->check();
  }
};

struct Runtime {
  using K7Init = int32_t (WINAPI *)();
  using K7Allowed = int32_t (WINAPI *)(const char *);
  using NumMethods = HRESULT (WINAPI *)(UInt32 *);
  using MethodProperty = HRESULT (WINAPI *)(UInt32, PROPID, PROPVARIANT *);
  std::vector<HMODULE> retained; // One task per worker; process exit owns unload.
  Func_CreateObject create = nullptr;
  Func_GetNumberOfFormats count = nullptr;
  Func_GetHandlerProperty2 property = nullptr;
  K7Allowed allowed_handler = nullptr;
  template<class F> F symbol(HMODULE m, const char *n) {
    auto p = GetProcAddress(m, n); if (!p) fail("missing official export");
    return reinterpret_cast<F>(p);
  }
  HMODULE load(const std::wstring &dir, const wchar_t *leaf) {
    HMODULE m = LoadLibraryExW((dir + L"\\" + leaf).c_str(), nullptr, LOAD_LIBRARY_SEARCH_SYSTEM32);
    if (!m) fail("official runtime load failed", HRESULT_FROM_WIN32(GetLastError()));
    retained.push_back(m); return m;
  }
  void init(const wchar_t *directory) {
    if (!directory || wcsnlen_s(directory, 32768) == 32768) fail("invalid runtime directory");
    std::wstring dir(directory);
    if (dir.size() < 3 || dir[1] != L':' || dir[2] != L'\\') fail("runtime directory must be trusted absolute local path");
    for (const wchar_t *leaf : {L"K7Base.dll", L"NanaZip.Codecs.dll", L"NanaZip.Core.dll", L"NanaZip.ZS.Codecs.dll"})
      if (GetModuleHandleW(leaf)) fail("archive runtime was loaded before worker initialization");
    HMODULE k7 = load(dir, L"K7Base.dll");
    exact(symbol<K7Init>(k7, "K7BaseInitialize")(), "K7 initialization failed");
    allowed_handler = symbol<K7Allowed>(k7, "K7BaseGetAllowedHandlerPolicy");
    load(dir, L"NanaZip.Codecs.dll");
    HMODULE core = load(dir, L"NanaZip.Core.dll");
    load(dir, L"NanaZip.ZS.Codecs.dll");
    create = symbol<Func_CreateObject>(core, "CreateObject");
    count = symbol<Func_GetNumberOfFormats>(core, "GetNumberOfFormats");
    property = symbol<Func_GetHandlerProperty2>(core, "GetHandlerProperty2");
    // First subset uses Core-local built-ins only. No claim of external SetCodecs support.
    UInt32 n = 0; exact(symbol<NumMethods>(core, "GetNumberOfMethods")(&n), "codec enumeration");
    if (n > 4096) fail("codec enumeration limit");
    auto prop = symbol<MethodProperty>(core, "GetMethodProperty");
    bool copy = false, lzma = false, lzma2 = false;
    for (UInt32 i = 0; i < n; ++i) {
      Variant v; exact(prop(i, NMethodPropID::kName, &v.v), "codec name");
      auto name = text(v.v);
      copy |= name == L"Copy"; lzma |= name == L"LZMA"; lzma2 |= name == L"LZMA2";
    }
    if (!copy || !lzma || !lzma2) fail("required Core built-in codec missing");
  }
  template<class T> void handler(const wchar_t *name, const char *policy_name, T **out, REFIID iid = IID_IInArchive) {
    if (!allowed_handler(policy_name)) fail("handler denied by official policy");
    UInt32 n = 0; exact(count(&n), "handler enumeration");
    if (n > 256) fail("handler enumeration limit");
    for (UInt32 i = 0; i < n; ++i) {
      Variant v; exact(property(i, NArchive::NHandlerPropID::kName, &v.v), "handler name");
      if (text(v.v) != name) continue;
      Variant cls; exact(property(i, NArchive::NHandlerPropID::kClassID, &cls.v), "handler class");
      if (cls.v.vt != VT_BSTR || SysStringByteLen(cls.v.bstrVal) != sizeof(GUID)) fail("invalid class GUID");
      GUID guid; std::memcpy(&guid, cls.v.bstrVal, sizeof(guid));
      exact(create(&guid, &iid, reinterpret_cast<void **>(out)), "handler creation");
      if (!*out) fail("null handler"); return;
    }
    fail("required official handler unavailable");
  }
  void single_handler(uint32_t mode, IInArchive **out) {
    switch (mode) {
      case 1: return handler(L"7z", "7z", out);
      case 2: return handler(L"zip", "zip", out);
      case 3: return handler(L"Rar5", "Rar5", out);
      case 4: return handler(L"Rar", "Rar", out);
      default: fail("invalid single handler mode");
    }
  }
};

// Use the same bounded, exact machine reader as the parent. Recheck on both
// sides of K7 initialization, independently of any parent operation snapshot.
extern "C" int qing_machine_policy_restricts_native() noexcept;
bool effective_policy_or_unknown() { return qing_machine_policy_restricts_native() != 0; }

void archive_health(IInArchive *arc) {
  for (PROPID id : {kpidErrorFlags, kpidWarningFlags, kpidNumErrors, kpidTailSize}) {
    Variant v; exact(arc->GetArchiveProperty(id, &v.v), "archive status query");
    if (number(v.v, true)) fail("archive reports errors warnings or tail");
  }
  for (PROPID id : {kpidError, kpidWarning}) {
    Variant v; exact(arc->GetArchiveProperty(id, &v.v), "archive diagnostic query");
    if (!text(v.v, true).empty()) fail("archive reports diagnostic text");
  }
}
// The official 7z handler renders a single LZMA-family coder as LZMA2:19,
// LZMA2:768k, etc. A space separates coders in a filter/encryption chain.
// The decoder itself owns dictionary properties and stream validation.
bool single_lzma_coder(std::wstring_view method) {
  if (method.starts_with(L"LZMA2:")) method.remove_prefix(6);
  else if (method.starts_with(L"LZMA:")) method.remove_prefix(5);
  else return false;
  if (method.empty() || method.size() > 5) return false;
  if (method.back() == L'k' || method.back() == L'm') method.remove_suffix(1);
  return !method.empty() && std::all_of(method.begin(), method.end(),
      [](wchar_t c) { return c >= L'0' && c <= L'9'; });
}
// Verification uses the official handler for every coder and every member;
// these display tokens only constrain eligibility, never replace codec property,
// dictionary, graph, CRC or completion checks in the handler. Keep the ordinary
// extraction subset unchanged. Reject unknown/truncated chains before any ACK.
constexpr bool verification_method(std::wstring_view method, bool zip, bool encrypted) {
  if (method.size() > 512) return false;
  unsigned count=0, ciphers=0;
  while (!method.empty()) {
    auto end=method.find(L' ');auto token=method.substr(0,end);
    if (token.empty() || ++count>16 || token.size()>128) return false;
    if (!std::all_of(token.begin(),token.end(),[](wchar_t c){return (c>=L'A'&&c<=L'Z')||(c>=L'a'&&c<=L'z')||(c>=L'0'&&c<=L'9')||c==L':'||c==L'-';})) return false;
    auto colon=token.find(L':');auto name=token.substr(0,colon);
    bool cipher=zip ? (name==L"AES-128"||name==L"AES-192"||name==L"AES-256"||name==L"ZipCrypto") : name==L"7zAES";
    if (cipher) {
      ++ciphers;if(!encrypted || (zip&&(ciphers>1||count!=1))) return false;
      if(zip) {if(colon!=token.npos) return false;}
      else {if(colon==token.npos) return false;auto rounds=token.substr(colon+1);
        if(rounds.empty()||rounds.size()>2||!std::all_of(rounds.begin(),rounds.end(),[](wchar_t c){return c>=L'0'&&c<=L'9';})) return false;}
    }
    else if (zip) {
      if (name!=L"Store"&&name!=L"Deflate"&&name!=L"Deflate64"&&name!=L"BZip2"&&name!=L"LZMA"&&name!=L"PPMd"&&name!=L"zstd"&&name!=L"xz") return false;
      if (count!=(encrypted?2u:1u) || end!=method.npos) return false;
    } else if (name!=L"Copy"&&name!=L"LZMA"&&name!=L"LZMA2"&&name!=L"PPMD"&&name!=L"BZip2"&&name!=L"Deflate"&&name!=L"Deflate64"&&name!=L"ZSTD"&&name!=L"BCJ"&&name!=L"BCJ2"&&name!=L"Delta"&&name!=L"ARM"&&name!=L"ARMT"&&name!=L"ARM64"&&name!=L"IA64"&&name!=L"PPC"&&name!=L"SPARC"&&name!=L"RISCV") return false;
    if(end==method.npos) break;
    method.remove_prefix(end+1);if(method.empty()) return false;
  }
  return count!=0 && (ciphers!=0)==encrypted && (!zip||count==(encrypted?2u:1u));
}
static_assert(!verification_method(L"Unknown", false, false));
static_assert(!verification_method(L"Unknown", true, false));
static_assert(!verification_method(L"Copy Copy Copy Copy Copy Copy Copy Copy Copy Copy Copy Copy Copy Copy Copy Copy Copy", false, false));
static_assert(!verification_method(L"LZMA2:" L"111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111", false, false));
static_assert(!verification_method(L"AES-256 Deflate Extra", true, true));
static_assert(!verification_method(L"BCJ2 LZMA2:19 7zAES:19", false, false));

// ZIP general-purpose bits 1 and 2 describe the Deflate encoder's level.
// The official handler exposes them as a suffix, not a separate coder.
constexpr bool direct_zip_method(std::wstring_view method, bool extended = true) {
  if (method == L"Store" || (extended && method == L"BZip2")) return true;
  const auto colon = method.find(L':');
  const auto coder = method.substr(0, colon);
  if (coder != L"Deflate" && !(extended && coder == L"Deflate64")) return false;
  if (colon == method.npos) return true;
  const auto level = method.substr(colon + 1);
  return level == L"Maximum" || level == L"Fast" || level == L"Fastest";
}
static_assert(direct_zip_method(L"Deflate:Maximum") && direct_zip_method(L"Deflate64"));
static_assert(!direct_zip_method(L"Deflate:") && !direct_zip_method(L"Deflate:Fast Other"));
static_assert(direct_zip_method(L"Deflate:Fast", false) && !direct_zip_method(L"Deflate64", false) &&
              !direct_zip_method(L"BZip2", false));
void manifest(IInArchive *arc, Shared &state, uint64_t source_size, uint32_t single_mode = 0,
              bool verification = false, const VolumeMap *rar = nullptr, bool direct = false,
              const Shared *approved = nullptr, bool plain_direct = false, bool plain_zip_test = false) {
  // Only the new single-archive fast path declines wrappers/tails. The original
  // listing and complete decoder retain authority over their compatibility;
  // no output handle has been requested. Split and post-decode health stay strict.
  if (single_mode && !rar) {
    for (PROPID id : {kpidOffset, kpidTailSize, kpidWarningFlags}) {
      Variant v; exact(arc->GetArchiveProperty(id, &v.v), "single layout query");
      if (number(v.v, true)) throw UnsupportedLayout{"single archive wrapper or warning"};
    }
    { Variant v; exact(arc->GetArchiveProperty(kpidPhySize, &v.v), "single physical size");
      if (number(v.v) != source_size) throw UnsupportedLayout{"single archive trailing layout"}; }
    { Variant v; exact(arc->GetArchiveProperty(kpidWarning, &v.v), "single warning query");
      if (!text(v.v, true).empty()) throw UnsupportedLayout{"single archive warning"}; }
  }
  archive_health(arc);
  { Variant v; exact(arc->GetArchiveProperty(kpidOffset, &v.v), "archive offset");
    if (number(v.v, true)) fail("embedded archive is outside supported method set"); }
  if (!rar) { Variant v; exact(arc->GetArchiveProperty(kpidPhySize, &v.v), "archive physical size");
    if (number(v.v) != source_size) fail("fixed volumes do not exactly contain archive"); }
  if (rar) {
    Variant count, first, extent;
    exact(arc->GetArchiveProperty(kpidNumVolumes, &count.v), "RAR volume count");
    exact(arc->GetArchiveProperty(kpidPhySize, &first.v), "RAR first volume extent");
    const auto used = number(count.v);
    const auto first_bytes = number(first.v);
    if (used != rar->sizes.size() || !first_bytes || first_bytes > rar->sizes[0])
      throw UnsupportedLayout{"RAR volume layout"};
    if (used > 1) exact(arc->GetArchiveProperty(kpidTotalPhySize, &extent.v), "RAR total extent");
    const auto physical = used == 1 ? first_bytes : number(extent.v);
    if (physical < first_bytes || physical > source_size || (used == 1 && physical != source_size))
      throw UnsupportedLayout{"RAR volume extent"};
  }
  bool solid = false, has_copy = false, has_compressed = false;
  { Variant v; exact(arc->GetArchiveProperty(kpidSolid, &v.v), "archive solid flag");
    solid = boolean(v.v, single_mode == 2 || rar); }
  UInt32 n = 0; exact(arc->GetNumberOfItems(&n), "manifest item count");
  if (plain_zip_test && (n < 2 || n > 4096))
    throw UnsupportedLayout{"ZIP member count outside parallel verification range"};
  if (approved && (solid != approved->solid || n != approved->items.size())) fail("decoder layout changed");
  state.solid = solid;
  if (!n && single_mode && !verification) throw UnsupportedLayout{"empty single archive"};
  if (direct && n > QZ_RAR_LIST_MAX_ITEMS) throw UnsupportedLayout{"direct manifest size limit"};
  if ((!n && !verification) || (!direct && n > MAX_ITEMS)) fail("manifest size limit");
  if (!approved) state.items.reserve(n);
  uint64_t name_units = 0, total = 0;
  const uint64_t name_limit = direct ? 32ull * 1024 * 1024 : MAX_MANIFEST_UNITS;
  for (UInt32 i = 0; i < n; ++i) {
    exact(state.check(), "cancelled");
    Item item; item.value.index = i;
    { Variant v; exact(arc->GetProperty(i, kpidPath, &v.v), "item path");
      if (plain_zip_test) {
        if (v.v.vt != VT_BSTR || !v.v.bstrVal) throw UnsupportedLayout{"ZIP member without a name"};
        std::wstring_view name(v.v.bstrVal, SysStringLen(v.v.bstrVal));
        if (name.empty() || name.size() > 32767 || name.size() > 1024 * 1024 - name_units ||
            name.find(L'\0') != name.npos || (!approved && !WideCharToMultiByte(
                CP_UTF8, WC_ERR_INVALID_CHARS, name.data(), static_cast<int>(name.size()), nullptr, 0, nullptr, nullptr)))
          throw UnsupportedLayout{"ZIP member names outside parallel verification range"};
      }
      item.name = text(v.v); }
    if (direct && item.name.size() > name_limit - name_units)
      throw UnsupportedLayout{"direct manifest names limit"};
    if (item.name.empty() || item.name.size() > name_limit - name_units) fail("manifest names limit");
    name_units += item.name.size();
    { Variant v; exact(arc->GetProperty(i, kpidIsDir, &v.v), "item type"); item.value.is_dir = boolean(v.v); }
    { Variant v; exact(arc->GetProperty(i, kpidSize, &v.v), "item size");
      item.value.size = number(v.v, item.value.is_dir != 0);
      if (item.value.is_dir && item.value.size) {
        if (plain_zip_test) throw UnsupportedLayout{"directory with payload"};
        fail("directory has payload");
      } }
    for (PROPID id : {kpidIsAnti, kpidIsAltStream, kpidIsAux, kpidIsDeleted}) {
      Variant v; exact(arc->GetProperty(i, id, &v.v), "item safety property");
      if (boolean(v.v)) {
        if (plain_zip_test) throw UnsupportedLayout{"special ZIP item"};
        fail("item is outside safe supported method set");
      }
    }
    for (PROPID id : {kpidSymLink, kpidHardLink, kpidNtReparse}) {
      Variant v; exact(arc->GetProperty(i, id, &v.v), "item link or security property");
      if (v.v.vt != VT_EMPTY) {
        if (plain_zip_test) throw UnsupportedLayout{"ZIP item with link metadata"};
        fail("link or security metadata outside subset");
      }
    }
    { Variant v; exact(arc->GetProperty(i, kpidNtSecure, &v.v), "item security property");
      if (v.v.vt != VT_EMPTY) throw UnsupportedLayout{"archived security descriptor"}; }
    if (rar) {
      for (PROPID id : {kpidSplitBefore, kpidSplitAfter}) {
        Variant v; exact(arc->GetProperty(i, id, &v.v), "RAR split status");
        if (boolean(v.v)) fail("RAR archive is missing a required volume");
      }
    }
    { Variant flag; exact(arc->GetProperty(i, kpidEncrypted, &flag.v), "item encryption");
      bool encrypted = boolean(flag.v); item.value.encrypted = encrypted;
      if (rar) {
        if (encrypted && state.operation->password.empty()) throw UnsupportedLayout{"RAR password required"};
      } else {
      Variant v; exact(arc->GetProperty(i, kpidMethod, &v.v), "item method");
      auto method = text(v.v, item.value.is_dir || item.value.size == 0);
      // This opt-in verifier splits only the two ordinary independent ZIP
      // methods. The normal test operation handles other members as a whole.
      if (plain_zip_test && (encrypted || !(direct_zip_method(method, false) ||
          (method.empty() && !item.value.size))))
        throw UnsupportedLayout{"ZIP method outside parallel verification subset"};
      if (single_mode && encrypted && !verification && !direct) throw UnsupportedLayout{"encrypted single archive"};
      if (verification || (direct && encrypted)) {
        if (encrypted && state.operation->password.empty()) {
          if (direct) throw UnsupportedLayout{"archive password required"};
          fail("password required");
        }
        if (!(method.empty() && item.value.size==0 && !encrypted) && !verification_method(method,single_mode==2,encrypted))
          throw UnsupportedLayout{"unsupported verification coder chain"};
        if (direct && single_mode == 1) has_compressed = true;
      } else if (single_mode == 2) {
        // In a direct selection the worker still decodes every member and
        // checks the full ledger. Only selected files obtain output handles.
        if (plain_direct && method == L"BZip2") state.zip_bzip2 = true;
        if (!method.empty() && !(plain_direct ? direct_zip_method(method)
                                              : method == L"Store" || method == L"Deflate"))
          throw UnsupportedLayout{"unsupported ZIP method"};
      } else if (encrypted) {
        auto pos = method.find(L" 7zAES:");
        auto rounds = pos == std::wstring::npos ? std::wstring_view{} : std::wstring_view(method).substr(pos + 7);
        auto coder = std::wstring_view(method).substr(0, pos);
        if (state.operation->password.empty() || rounds.empty() || rounds.size() > 2 ||
            !std::all_of(rounds.begin(), rounds.end(), [](wchar_t c) { return c >= L'0' && c <= L'9'; }) ||
            !single_lzma_coder(coder)) fail("unexpected encrypted item method");
        has_compressed = true;
      } else if (item.value.size && !state.operation->password.empty() && !verification && !direct) fail("mixed encrypted item layout");
      else if (method == L"Copy") has_copy = true;
      // The direct worker always decodes the complete archive, including
      // unselected BCJ-filtered executables in application bundles. Split,
      // encrypted and multi-stream BCJ2 layouts retain their original paths.
      else if (single_lzma_coder(method) ||
               (plain_direct && single_mode == 1 && method.starts_with(L"BCJ ") &&
                single_lzma_coder(std::wstring_view(method).substr(4)))) has_compressed = true;
      else if (item.value.size || !method.empty()) {
        if (single_mode) throw UnsupportedLayout{"unsupported 7z method"};
        fail("unexpected 7z item method");
      } } }
    { Variant v; exact(arc->GetProperty(i, kpidAttrib, &v.v), "item attributes");
      if (v.v.vt != VT_EMPTY) {
        if (v.v.vt != VT_UI4) fail("invalid attributes type");
        item.value.attrs_present = 1; item.value.attrs = v.v.ulVal;
        if (item.value.attrs & FILE_ATTRIBUTE_REPARSE_POINT) {
          if (plain_zip_test) throw UnsupportedLayout{"ZIP item with reparse attributes"};
          fail("reparse attribute");
        }
      } }
    { Variant v; exact(arc->GetProperty(i, kpidCRC, &v.v), "item CRC property");
      if (v.v.vt != VT_EMPTY) {
        if (v.v.vt != VT_UI4) fail("invalid CRC property type");
        item.value.crc_present = 1; item.value.crc = v.v.ulVal;
      } else if (plain_zip_test && !item.value.is_dir) throw UnsupportedLayout{"ZIP member without CRC"}; }
    { Variant v; exact(arc->GetProperty(i, kpidCTime, &v.v), "item creation time"); item.value.ctime = time_value(v.v); }
    { Variant v; exact(arc->GetProperty(i, kpidATime, &v.v), "item access time"); item.value.atime = time_value(v.v); }
    { Variant v; exact(arc->GetProperty(i, kpidMTime, &v.v), "item modification time"); item.value.mtime = time_value(v.v); }
    if (item.value.size > UINT64_MAX - total) fail("total size overflow"); total += item.value.size;
    if (approved) {
      const auto &original = approved->items[i];
      const auto &a = original.value, &b = item.value;
      if (original.name != item.name || a.size != b.size || a.is_dir != b.is_dir ||
          a.attrs_present != b.attrs_present || a.attrs != b.attrs || a.encrypted != b.encrypted ||
          a.crc_present != b.crc_present || a.crc != b.crc)
        fail("decoder manifest changed");
    } else state.items.push_back(std::move(item));
  }
  // Only positive layout identifications may defer to the existing decoder.
  // Decide before the manifest ACK, granting output handles, or extracting.
  if (!rar && !verification && ((solid && !has_compressed) || (has_copy && has_compressed)))
    throw UnsupportedLayout{"unsupported 7z method combination"};
  if (approved) return; // No second manifest ACK or output capability.
  state.total = total;
}

void approve_manifest(Shared &state, bool allow_no_output) {
  auto n = static_cast<uint32_t>(state.items.size());
  state.gotten.resize(n); state.prepared.resize(n); state.done.resize(n); state.bytes.resize(n);
  std::vector<QzSelectedItem> values; values.reserve(n);
  for (auto &item : state.items) {
    item.value.name = item.name.data(); item.value.name_units = uint32_t(item.name.size());
    values.push_back(item.value);
  }
  std::vector<uint8_t> acknowledgement(n, 0xFF);
  exact(state.host.accept_manifest(state.host.context, values.data(), n, acknowledgement.data()), "manifest rejected by trusted host");
  bool any = false;
  for (uint8_t b : acknowledgement) { if (b > 1) fail("incomplete or invalid selection acknowledgement"); any |= b != 0; }
  if (!any && !allow_no_output) fail("no requested archive entries matched");
  state.selected.assign(acknowledgement.begin(), acknowledgement.end()); // Host never saw this storage.
}

constexpr uint64_t mib = 1024 * 1024;

// These are eligibility checks only. Unknown size spellings, large dictionaries
// and dependency-bearing layouts keep the one original handler.
constexpr bool bounded_dictionary(std::wstring_view size) {
  if (size.empty() || size.size() > 6) return false;
  unsigned limit = 26; // Unsuffixed values are log2(bytes).
  if (size.back() == L'k' || size.back() == L'K') { limit = 65536; size.remove_suffix(1); }
  else if (size.back() == L'm' || size.back() == L'M') { limit = 64; size.remove_suffix(1); }
  unsigned value = 0;
  for (auto ch : size) {
    if (ch < L'0' || ch > L'9') return false;
    value = value * 10 + unsigned(ch - L'0');
  }
  return value && value <= limit;
}
static_assert(bounded_dictionary(L"24") && bounded_dictionary(L"64M") && bounded_dictionary(L"768k"));
static_assert(!bounded_dictionary(L"27") && !bounded_dictionary(L"128m") && !bounded_dictionary(L"1G"));

struct DecodeGroup {
  UInt32 first, end, block;
  uint64_t size;
  bool operator==(const DecodeGroup &) const = default;
};

// Rar5Handler prints both 'c' markers from the same compatibility bit.
// Directories have no dictionary suffix. Never infer a size from the last
// token of an unfamiliar method or admit a dictionary larger than 64 MiB.
constexpr int rar5_method_level(std::wstring_view method, bool directory = false) {
  const bool compat = method.starts_with(L"v7c:");
  if (compat) method.remove_prefix(4);
  else if (method.starts_with(L"v6:") || method.starts_with(L"v7:")) method.remove_prefix(3);
  else return -1;
  if (method.size() < 2 || method[0] != L'm' || method[1] < L'0' || method[1] > L'5') return -1;
  const int level = method[1] - L'0';
  method.remove_prefix(2);
  if (directory) return method.empty() ? level : -1;
  if (compat) {
    if (!method.ends_with(L":c")) return -1;
    method.remove_suffix(2);
  }
  if (method.size() < 3 || method.front() != L':' || method[1] == L'0' ||
      (method.back() != L'K' && method.back() != L'M')) return -1;
  return bounded_dictionary(method.substr(1)) ? level : -1;
}
static_assert(rar5_method_level(L"v6:m3:8M") == 3 && rar5_method_level(L"v6:m0", true) == 0);
static_assert(rar5_method_level(L"v7:m5:512K") == 5 && rar5_method_level(L"v7c:m3:64M:c") == 3);
static_assert(rar5_method_level(L"v7c:m3:8M") < 0 && rar5_method_level(L"v6:m3:8M:c") < 0);
static_assert(rar5_method_level(L"v7c:m3:128M:c") < 0 && rar5_method_level(L"v8:m3:2M") < 0);

// Rar5Handler::Extract walks back from each solid file to the preceding
// non-solid entry. Its block count includes directories. Keep every such
// interval together and reject dependencies that could cross a copy link
// or service record. Each replica must prove the same partition before use.
bool rar5_groups(IInArchive *arc, const Shared &state, std::vector<DecodeGroup> &groups) {
  Variant solid, count;
  if (arc->GetArchiveProperty(kpidSolid, &solid.v) != S_OK || solid.v.vt != VT_BOOL ||
      solid.v.boolVal != (state.solid ? VARIANT_TRUE : VARIANT_FALSE) ||
      arc->GetArchiveProperty(kpidNumBlocks, &count.v) != S_OK || count.v.vt != VT_UI4 ||
      count.v.ulVal < 2 || count.v.ulVal > state.items.size()) return false;
  for (PROPID id : {kpidIsVolume, kpidEncrypted}) {
    Variant flag;
    if (arc->GetArchiveProperty(id, &flag.v) != S_OK || flag.v.vt != VT_BOOL ||
        flag.v.boolVal != VARIANT_FALSE) return false;
  }
  groups.reserve(count.v.ulVal);
  bool have_reset = false, have_dependency = false;
  for (UInt32 i = 0; i < state.items.size(); ++i) {
    exact(state.check(), "cancelled");
    const auto &item = state.items[i].value;
    for (PROPID id : {kpidIsAltStream, kpidSplitBefore, kpidSplitAfter, kpidEncrypted}) {
      Variant flag;
      if (arc->GetProperty(i, id, &flag.v) != S_OK || flag.v.vt != VT_BOOL ||
          flag.v.boolVal != VARIANT_FALSE) return false;
    }
    Variant dependent, copy, value;
    if (arc->GetProperty(i, kpidSolid, &dependent.v) != S_OK || dependent.v.vt != VT_BOOL ||
        (dependent.v.boolVal != VARIANT_TRUE && dependent.v.boolVal != VARIANT_FALSE) ||
        arc->GetProperty(i, kpidCopyLink, &copy.v) != S_OK || copy.v.vt != VT_EMPTY ||
        arc->GetProperty(i, kpidMethod, &value.v) != S_OK || value.v.vt != VT_BSTR) return false;
    const int level = rar5_method_level(text(value.v), item.is_dir != 0);
    if (level < 0 || (state.solid && item.size && !item.crc_present)) return false;
    if (dependent.v.boolVal == VARIANT_FALSE) {
      // Stored files use CopyCoder. Neither they nor empty entries prove
      // that the LZ decoder started a fresh dictionary for later members.
      have_reset = level > 0 && item.size != 0 && !item.is_dir;
      groups.push_back({i, i + 1, static_cast<UInt32>(groups.size()), item.size});
    } else {
      if (!state.solid || !have_reset) return false;
      have_dependency = true;
      groups.back().end = i + 1;
      groups.back().size += item.size; // Manifest already checked the total.
    }
  }
  return groups.size() == count.v.ulVal && have_dependency == state.solid;
}

// NanaZip's 7zIn.cpp FillLinks maps every item inside a folder (including
// intervening empty files and directories) to that folder's kpidBlock. Extract
// starts decoding at the first member of each requested folder. Never divide
// that interval between handlers, even if its members have individual CRCs.
bool decode_groups(IInArchive *arc, const Shared &state, uint32_t mode, std::vector<DecodeGroup> &groups) {
  if (mode == 3) return rar5_groups(arc, state, groups);
  uint32_t blocks = 0, next_block = 0;
  if (mode == 1) {
    Variant count;
    if (arc->GetArchiveProperty(kpidNumBlocks, &count.v) != S_OK || count.v.vt != VT_UI4) return false;
    blocks = count.v.ulVal;
    if (blocks < 2 || blocks > state.items.size()) return false;
  } else if (mode == 4) {
    Variant solid;
    if (arc->GetArchiveProperty(kpidSolid, &solid.v) != S_OK ||
        solid.v.vt != VT_BOOL || solid.v.boolVal != VARIANT_FALSE) return false;
  }
  groups.reserve(state.items.size());
  for (UInt32 i = 0; i < state.items.size(); ++i) {
    exact(state.check(), "cancelled");
    const auto &item = state.items[i].value;
    UInt32 id = NONE;
    if (mode == 1) {
      Variant block;
      if (arc->GetProperty(i, kpidBlock, &block.v) != S_OK) return false;
      if (block.v.vt == VT_UI4 && block.v.ulVal < blocks) id = block.v.ulVal;
      else if (block.v.vt != VT_EMPTY || item.size) return false;
    }
    if (id != NONE && !groups.empty() && groups.back().block == id) {
      groups.back().end = i + 1;
      groups.back().size += item.size; // Already overflow-checked by manifest.
    } else {
      if (id != NONE && id != next_block++) return false; // Gap, reorder or disjoint repeat.
      groups.push_back({i, i + 1, id, item.size});
    }
    if (item.is_dir || mode == 2) continue;
    if (mode == 4) {
      Variant dependent, copy;
      if (arc->GetProperty(i, kpidSolid, &dependent.v) != S_OK ||
          dependent.v.vt != VT_BOOL || dependent.v.boolVal != VARIANT_FALSE ||
          arc->GetProperty(i, kpidCopyLink, &copy.v) != S_OK || copy.v.vt != VT_EMPTY) return false;
    }
    if (!item.size && id == NONE) continue;
    Variant value;
    if (arc->GetProperty(i, kpidMethod, &value.v) != S_OK || value.v.vt != VT_BSTR) return false;
    auto method = text(value.v);
    if (mode == 1 && method == L"Copy") continue;
    // 7z: LZMA2:24, BCJ LZMA2:24 or LZMA:12m. Classic RAR: m3:22.
    auto colon = method.rfind(L':');
    if (colon == method.npos || !bounded_dictionary(std::wstring_view(method).substr(colon + 1))) return false;
  }
  return next_block == blocks;
}

uint32_t decoder_count(IInArchive *arc, const Shared &state, uint32_t mode,
                       uint32_t version, std::vector<DecodeGroup> &groups, bool verifying = false) {
  const auto total = state.total.load();
  // A BZip2 handler manages its own codec workers and memory. A direct
  // stream avoids staging unselected members without multiplying decoders.
  if (state.zip_bzip2 || state.items.size() > 4096 || total < 8 * mib) return 0;
  size_t names = 0;
  for (size_t i = 0; i < state.items.size(); ++i) {
    const auto &item = state.items[i];
    names += item.name.size();
    // ZIP groups are independent. Keep unselected groups in the same
    // verification ledger; their output streams remain discard-only.
    if ((!verifying && mode != 2 && !state.selected[i]) || item.value.encrypted || names > mib) return 0;
  }
  if (mode == 3 && state.solid && version < 2) return 0;
  if (!decode_groups(arc, state, mode, groups)) return 0;
  uint32_t medium = 0, large = 0, substantial = 0;
  uint64_t largest = 0;
  for (const auto &group : groups) {
    if (group.size >= mib / 8) ++medium;
    if (group.size >= mib / 2) ++large;
    if (group.size >= 2 * mib) ++substantial;
    largest = std::max(largest, group.size);
  }
  // A package of 128-512 KiB members can keep several decoders busy,
  // but repeatedly opening a very long directory costs more than it saves.
  // Require enough aggregate work and bound the replicas in that case.
  if (version >= 2 && medium >= 32 && total >= 16 * mib && state.items.size() <= 1024)
    large = std::max(large, 8u);
  MEMORYSTATUSEX memory{sizeof(MEMORYSTATUSEX)};
  if (!GlobalMemoryStatusEx(&memory)) return 0;
  // Charge each replica for the entire worker's private commit after Open
  // (including archive metadata) plus dictionary and codec scratch space.
  PROCESS_MEMORY_COUNTERS_EX counters{};
  if (!GetProcessMemoryInfo(GetCurrentProcess(), reinterpret_cast<PROCESS_MEMORY_COUNTERS *>(&counters),
                            sizeof(counters))) return 0;
  const uint64_t per_decoder = (mode == 2 ? 32 : mode == 4 ? 384 : 128) * mib + counters.PrivateUsage;
  const uint64_t available = std::min(memory.ullAvailPhys, memory.ullAvailPageFile);
  const auto lanes = static_cast<uint32_t>(std::min<uint64_t>({
      large, version == 1 ? 8u : uint32_t(QZ_MAX_DIRECT_LANES),
      std::thread::hardware_concurrency(), available / 8 / per_decoder}));
  // Two sizable blocks can occur with separate BCJ folders or RAR5 solid
  // groups. Keep one handler when the second block contributes little work.
  const bool allow_pair = mode == 1 || (mode == 3 && state.solid);
  if (lanes < 2 || (lanes == 2 && (version == 1 || !allow_pair || substantial < 2 ||
                                  total - largest < total / 8))) return 0;
  return lanes;
}

bool single_thread_7z(IInArchive *archive) {
  // Limit both LZMA2's block workers and the BCJ filter mixer. This is an
  // internal budget for outer parallelism, never a user thread-limit ACK.
  Ref<ISetProperties> properties;
  if (archive->QueryInterface(IID_ISetProperties, reinterpret_cast<void **>(properties.put())) != S_OK)
    return false;
  const wchar_t *names[] = {L"mt", L"mtf"};
  PROPVARIANT values[2]{};
  values[0].vt = VT_UI4; values[0].ulVal = 1;
  values[1].vt = VT_BOOL; values[1].boolVal = VARIANT_FALSE;
  return properties->SetProperties(names, values, 2) == S_OK;
}

void extract_parallel(Runtime &runtime, IInArchive *first, const VolumeMap &map,
                      const std::shared_ptr<Shared> &state, uint32_t mode, uint32_t lanes,
                      std::vector<DecodeGroup> &groups, bool verifying) {
  const bool rar = mode >= 3;
  struct Decoder {
    Ref<IInStream> stream;
    Ref<IArchiveOpenCallback> open;
    Ref<IInArchive> archive;
    std::vector<UInt32> indices;
    uint64_t size = 0;
  };
  std::array<Decoder, QZ_MAX_DIRECT_LANES> decoders;
  // Independent handlers/cursors, all reading the same immutable pinned source.
  // Recheck each fresh handler before any of them requests an output file.
  for (uint32_t i = 1; i < lanes; ++i) {
    auto &d = decoders[i];
    exact(state->check(), "cancelled");
    runtime.single_handler(mode, d.archive.put());
    if (mode == 1 && !single_thread_7z(d.archive.get())) fail("inconsistent 7z partition properties");
    *d.stream.put() = new VolumeStream(state->operation, 0, map.sizes[0]);
    *d.open.put() = new OpenCallback(map, rar, true, rar);
    const UInt64 start = 0;
    exact(d.archive->Open(d.stream.get(), &start, d.open.get()), "partition archive Open failed");
    Shared check(state->operation);
    try {
      manifest(d.archive.get(), check, map.total, mode, verifying, rar ? &map : nullptr,
               !verifying, state.get(), !verifying, verifying);
      if (mode == 1 || mode == 3) {
        std::vector<DecodeGroup> observed;
        if (!decode_groups(d.archive.get(), *state, mode, observed) || observed != groups)
          fail("decoder partition layout changed");
      }
    } catch (const UnsupportedLayout &) {
      fail("decoder layout changed after manifest approval");
    }
  }
  // Longest groups first balances uneven sizes. The SDK requires the final
  // index list for each Extract call in ascending order, including directories.
  std::sort(groups.begin(), groups.end(), [](const DecodeGroup &a, const DecodeGroup &b) {
    return a.size > b.size;
  });
  for (const auto &group : groups) {
    auto &d = *std::min_element(decoders.begin(), decoders.begin() + lanes,
        [](const Decoder &a, const Decoder &b) { return a.size < b.size; });
    for (auto index = group.first; index < group.end; ++index) d.indices.push_back(index);
    d.size += group.size;
  }
  exact(state->operation->observe(QZ_TRACE_DIRECT_LANES, NONE, 0, 0, lanes), "parallel decoder trace failed");
  auto run = [&](uint32_t lane) {
    state->operation->call([&]() -> HRESULT {
      auto &d = decoders[lane];
      auto *archive = lane ? d.archive.get() : first;
      std::sort(d.indices.begin(), d.indices.end());
      Ref<ExtractCallback> callback(new ExtractCallback(state, std::move(d.indices)));
      callback->extract_subset(archive);
      archive_health(archive);
      if (lane) exact(archive->Close(), "partition archive Close failed");
      return state->check();
    });
  };
  // Join even on thread creation failure. The outer operation validates the
  // complete ledger and closes the original handler only after all joins.
  std::vector<std::jthread> threads;
  threads.reserve(lanes - 1);
  try {
    for (uint32_t i = 1; i < lanes; ++i) threads.emplace_back(run, i);
  } catch (...) {
    state->record(E_FAIL); // Stop any already-running partitions before joining.
    throw;
  }
  run(0);
}
void reason(QzSelectedReceipt &r, const char *s) { strncpy_s(r.reason, sizeof(r.reason), s, _TRUNCATE); }
} // namespace qzip_nana_bridge
using namespace qzip_nana_bridge;

static HRESULT extract_selected_impl(const QzSelectedRequest *request, QzSelectedReceipt *receipt, const wchar_t *password, uint32_t units, uint32_t thread_limit, bool verification = false, uint32_t cp_present = 0, uint32_t codepage = 0, bool reuse = false, bool direct = false, uint32_t parallel = 0) {
  if (!receipt) return E_POINTER;
  *receipt = {}; receipt->outcome = QZ_SELECTED_FAILED; receipt->result = E_FAIL;
  std::shared_ptr<OperationStatus> operation;
  std::shared_ptr<Shared> state;
  try {
    static std::atomic<bool> called{false};
    if (called.exchange(true)) fail("one task per isolated worker required");
    if (!request || request->abi_version != 1 || request->struct_bytes != sizeof(QzSelectedRequest) || !request->host)
      fail("invalid request ABI");
    if (verification && request->reserved != 1 && request->reserved != 2) fail("verification requires single archive mode");
    const bool verify_zip = verification && parallel;
    if (verify_zip && (request->reserved != 2 || thread_limit || units || cp_present || direct || reuse))
      fail("invalid parallel ZIP verification request");
    const auto host_snapshot = *request->host;
    const auto &host = host_snapshot;
    if (host.abi_version != 1 || host.struct_bytes != sizeof(QzSelectedHost) || !host.read_volume_at ||
        !host.accept_manifest || !host.prepare_private_tree || !host.open_private_output || !host.write_private_output ||
        !host.close_private_output || !host.cancelled || !host.progress || !host.trace) fail("invalid host ABI");
    if (host.cancelled(host.context)) fail("cancelled", E_ABORT);
    if (units > 32767 || (units && !password)) fail("invalid password frame length");
    operation = std::make_shared<OperationStatus>(host, units ? std::wstring_view(password, units) : std::wstring_view{});
    const bool rar = direct && (request->reserved == 3 || request->reserved == 4);
    VolumeMap map = rar ? VolumeMap(request->volumes, request->volume_count, operation)
                        : VolumeMap(*request, operation); // Own names/sizes.
    if (effective_policy_or_unknown()) {
      if (host.cancelled(host.context)) fail("cancelled", E_ABORT);
      fail("active or unknown policy: selected worker unavailable", E_ACCESSDENIED);
    }
    Runtime runtime; runtime.init(request->sealed_runtime_directory);
    // Recheck conservatively before Open; no claim of atomic policy epochs.
    if (effective_policy_or_unknown()) {
      if (host.cancelled(host.context)) fail("cancelled", E_ABORT);
      fail("policy changed before Open: selected worker unavailable", E_ACCESSDENIED);
    }
    Ref<IInArchive> split;
    Ref<IInArchive> inner;
    Ref<IInStream> first(new VolumeStream(operation, 0, map.sizes[0]));
    Ref<IArchiveOpenCallback> inner_callback(new OpenCallback(map, rar, request->reserved != 0, rar));
    Ref<IArchiveOpenCallback> outer_callback;
    Ref<IInArchiveGetStream> joined_provider;
    Ref<ISequentialInStream> joined_sequential;
    Ref<IInStream> joined;
    UInt64 start = 0;
    if (request->reserved) {
      if (units && !verification && !direct) throw UnsupportedLayout{"password on single archive"};
      runtime.single_handler(request->reserved, inner.put());
      if (thread_limit || cp_present) {
        Ref<ISetProperties> properties;
        exact(inner->QueryInterface(IID_ISetProperties, reinterpret_cast<void **>(properties.put())), "decoder thread property interface");
        const wchar_t *names[2]; PROPVARIANT values[2]{}; uint32_t count=0;
        if(thread_limit){names[count]=L"mt";values[count].vt=VT_UI4;values[count++].ulVal=thread_limit;}
        if(cp_present){names[count]=L"cp";values[count].vt=VT_UI4;values[count++].ulVal=codepage;}
        exact(properties->SetProperties(names, values, count), "decoder properties rejected");
        if(thread_limit) exact(host.trace(host.context, QZ_TRACE_THREADS_APPLIED, 0, 0, S_OK, thread_limit), "thread limit acknowledgement failed");
      }
      exact(inner->Open(first.get(), &start, inner_callback.get()), "single archive Open failed");
    } else {
    runtime.handler(L"Split", "Split", split.put());
    *outer_callback.put() = new OpenCallback(map, true);
    exact(split->Open(first.get(), &start, outer_callback.get()), "Split Open failed");
    archive_health(split.get());
    UInt32 split_items = 0; exact(split->GetNumberOfItems(&split_items), "Split item count");
    if (split_items != 1) fail("unexpected Split root");
    { Variant v; exact(split->GetArchiveProperty(kpidMainSubfile, &v.v), "Split main item");
      if (number(v.v) != 0) fail("unexpected Split main item"); }
    exact(split->QueryInterface(IID_IInArchiveGetStream, reinterpret_cast<void **>(joined_provider.put())), "Split stream interface");
    exact(joined_provider->GetStream(0, joined_sequential.put()), "Split joined stream");
    if (!joined_sequential.get()) fail("null Split joined stream");
    exact(joined_sequential->QueryInterface(IID_IInStream, reinterpret_cast<void **>(joined.put())), "Split stream must be seekable");
    runtime.handler(L"7z", "7z", inner.put());
    exact(inner->Open(joined.get(), &start, inner_callback.get()), "7z Open failed");
    }
    state = std::make_shared<Shared>(operation);
    state->reuse=reuse; state->direct=direct;
    if (reuse && (verification || units || thread_limit || (cp_present && !direct) || parallel ||
        (direct ? request->reserved != 2 || map.sizes.size() != 1 : request->reserved != 0)))
      fail("invalid reuse configuration");
    manifest(inner.get(), *state, map.total, request->reserved, verification, rar ? &map : nullptr, direct,
             nullptr, direct && !thread_limit && !units && map.sizes.size() == 1, verify_zip);
    exact(state->check(), "cancelled");
    std::vector<DecodeGroup> groups;
    uint32_t lanes = 0;
    if (verify_zip) {
      lanes = decoder_count(inner.get(), *state, 2, parallel, groups, true);
      if (!lanes) throw UnsupportedLayout{"ZIP has insufficient independent verification work"};
    }
    // Direct jobs may have a nonempty, validated selection all of whose
    // destinations were skipped. Still require the complete decode ledger.
    approve_manifest(*state, verification || (direct && (!parallel || request->reserved == 2)));
    if (verify_zip && std::find(state->selected.begin(), state->selected.end(), 1) != state->selected.end())
      fail("parallel verification cannot accept output handles");
    exact(host.prepare_private_tree(host.context), "private selected directory preparation");
    if (parallel && direct && !thread_limit && !units && request->reserved && map.sizes.size() == 1)
      lanes = decoder_count(inner.get(), *state, request->reserved, parallel, groups);
    std::vector<UInt32> indices;
    if (lanes && (request->reserved != 1 || single_thread_7z(inner.get()))) {
      extract_parallel(runtime, inner.get(), map, state, request->reserved, lanes, groups, verify_zip);
    } else {
      Ref<ExtractCallback> callback(new ExtractCallback(state));
      if(reuse){for(UInt32 i=0;i<state->selected.size();++i)if(state->selected[i])indices.push_back(i);if(indices.empty())fail("empty reuse selection");}
      exact(inner->Extract(reuse ? indices.data() : nullptr, reuse ? UInt32(indices.size()) : UINT32_MAX, 0, callback.get()), "official extraction failed");
      if (!callback->idle()) fail("unfinished archive operation");
    }
    exact(state->check(), "source callback failed or cancelled");
    archive_health(inner.get());
    if (state->streams_open.load() || state->item_errors.load() || state->block_errors.load() ||
        (!reuse && (state->decoded.load() != state->total.load() || std::find(state->done.begin(), state->done.end(), 0) != state->done.end())))
      fail("incomplete all-item completion ledger");
    if(reuse) for(UInt32 i:indices) if(!state->done[i] || state->bytes[i]!=state->items[i].value.size) fail("incomplete selected completion ledger");
    exact(inner->Close(), "archive Close failed"); if (split.get()) exact(split->Close(), "Split Close failed");
    exact(operation->check(), "callback failed or cancelled during Close");
    if (state->streams_open.load()) fail("output streams retained after Close");
    receipt->outcome = QZ_SELECTED_DECODED_PRIVATE; receipt->result = S_OK;
    reason(*receipt, "private decode only; worker exit and host verification still required");
  } catch (const UnsupportedLayout &e) {
    receipt->outcome = QZ_SELECTED_UNSUPPORTED_LAYOUT; receipt->result = S_OK; reason(*receipt, e.reason);
  } catch (const Failure &e) { receipt->result = FAILED(e.hr) ? e.hr : E_FAIL; reason(*receipt, e.reason); }
  catch (const std::bad_alloc &) { receipt->result = E_OUTOFMEMORY; reason(*receipt, "allocation failed"); }
  catch (...) { receipt->result = E_FAIL; reason(*receipt, "bridge exception"); }
  // All local COM references have now been released. Catch late close/destructor
  // callbacks too; parent still requires complete IPC AND actual worker exit.
  if (operation && operation->check() != S_OK) {
    receipt->outcome = QZ_SELECTED_FAILED;
    receipt->result = operation->first_error.load();
    reason(*receipt, "sticky source callback failure or cancellation");
  }
  if (state && receipt->outcome != QZ_SELECTED_UNSUPPORTED_LAYOUT) {
    receipt->item_count = uint32_t(state->items.size());
    receipt->completion_count = uint32_t(std::count(state->done.begin(), state->done.end(), uint8_t(1)));
    receipt->item_errors = state->item_errors; receipt->block_errors = state->block_errors;
    receipt->streams_open = state->streams_open;
    receipt->decoded_bytes = state->decoded; receipt->selected_bytes = state->selected_bytes;
  }
  return receipt->result;
}

extern "C" HRESULT __stdcall qz_extract_selected_reusing_verified(const QzSelectedRequest *request, QzSelectedReceipt *receipt, const wchar_t *password, uint32_t units, uint32_t reuse) {
  if(reuse>1)return E_INVALIDARG;
  return extract_selected_impl(request,receipt,password,units,0,false,0,0,reuse!=0);
}
extern "C" HRESULT __stdcall qz_extract_selected_with_password(const QzSelectedRequest *request, QzSelectedReceipt *receipt, const wchar_t *password, uint32_t units) {
  return extract_selected_impl(request, receipt, password, units, 0);
}
extern "C" HRESULT __stdcall qz_verify_single_with_threads(const QzSelectedRequest *request, QzSelectedReceipt *receipt, uint32_t threads, const wchar_t *password, uint32_t units, uint32_t cp_present, uint32_t codepage) {
  return extract_selected_impl(request, receipt, password, units, threads, true, cp_present, codepage);
}
extern "C" HRESULT __stdcall qz_verify_parallel_zip(const QzSelectedRequest *request, QzSelectedReceipt *receipt) {
  return extract_selected_impl(request, receipt, nullptr, 0, 0, true, 0, 0, false, false, 2);
}
extern "C" HRESULT __stdcall qz_extract_single_with_threads(const QzSelectedRequest *request, QzSelectedReceipt *receipt, uint32_t threads) {
  return extract_selected_impl(request, receipt, nullptr, 0, threads);
}

// A legacy ZIP uses the same single handler for mapping and decoding. No
// extra lane can accidentally reopen its directory under a different OEM page.
extern "C" HRESULT __stdcall qz_extract_named_zip(const QzSelectedRequest *request,
    QzSelectedReceipt *receipt, uint32_t threads, uint32_t codepage, bool items_only) {
  if (!request || request->reserved != 2 || (items_only && threads)) return E_INVALIDARG;
  return extract_selected_impl(request, receipt, nullptr, 0, threads, false, 1, codepage, items_only, true, 0);
}

// One independent, public ZIP. The parent chooses this route only after
// full proof validation or a separate user-initiated item recovery request.
extern "C" HRESULT __stdcall qz_extract_zip_items(const QzSelectedRequest *request, QzSelectedReceipt *receipt) {
  if (!request || request->reserved != 2) return E_INVALIDARG;
  return extract_selected_impl(request, receipt, nullptr, 0, 0, false, 0, 0, true, true, 0);
}

extern "C" HRESULT __stdcall qz_extract_direct(const QzSelectedRequest *request,
    QzSelectedReceipt *receipt, uint32_t threads, const wchar_t *password, uint32_t units, uint32_t parallel) {
  if (parallel > 2) return E_INVALIDARG;
  return extract_selected_impl(request, receipt, password, units, threads, false, 0, 0, false, true, parallel);
}

extern "C" HRESULT __stdcall qz_extract_selected(const QzSelectedRequest *request, QzSelectedReceipt *receipt) {
  return qz_extract_selected_with_password(request, receipt, nullptr, 0);
}

#include "create_zip.inc"
#include "zip_append.inc"

#include "zip_list.inc"
#include "rar_list.inc"
