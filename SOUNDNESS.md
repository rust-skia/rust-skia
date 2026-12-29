# Soundness

Safe Rust code that uses skia-safe should never cause undefined behavior, such as reading freed
memory or a data race. Skia is written in C++ and leaves many of the rules that prevent this to its
users. This document lists where skia-safe doesn't reach that goal yet, what stays dangerous in
general, and why some functions are harder to use in Rust than in C++.

- [Open issues](#open-issues)
- [What stays dangerous](#what-stays-dangerous)
- [Why the Rust API differs from C++](#why-the-rust-api-differs-from-c)
- [How it is tested](#how-it-is-tested)

If you find a way to cause undefined behavior from safe code that isn't listed here, please
[open an issue](https://github.com/rust-skia/rust-skia/issues).

## Open issues

In these cases, code without `unsafe` can still cause undefined behavior.

| What to avoid | Why |
| --- | --- |
| Dropping an `Image` of a Ganesh `DirectContext`, or something that holds one, such as a `Picture`, on another thread while the context is in use | `Image` is `Send` and `Sync`, because most images are thread-safe. The compiler can't tell the ones on the GPU apart. The [documentation of `Image`](https://docs.rs/skia-safe/latest/skia_safe/type.Image.html) names the other functions that need the thread of the context. |
| Drawing a Graphite image on a surface of another Graphite `Context` | Skia doesn't compare the contexts. On Vulkan, this uses a texture of one device on another. Ganesh does compare them. |
| Drawing a `Mesh` with buffers on the GPU on a surface of another `DirectContext` | Skia doesn't compare the contexts of the buffers and the surface. |
| Appending an SVG node to itself or to one of its descendants | Rendering never ends, and overflows the stack. |
| Calling functions that take `&self`, but that change an object in C++ | The compiler may assume that the object doesn't change. No wrong result is known. [BorrowSanitizer findings](docs/borrow-sanitizer.md) lists the functions. |

## What stays dangerous

**Bugs in Skia.** skia-safe can only check how Skia is called. A bug inside of Skia, for example in a
decoder, affects Rust programs just like C++ programs. If you decode images, fonts, or SVG files from
untrusted sources, update regularly and consider a separate process.

**Native handles.** Functions that take or return a texture, a device, or another handle of a graphics
API are `unsafe`. Skia uses the handle without a check, and in most cases it doesn't keep the object
behind it alive. The `# Safety` section of each function says what you have to guarantee. On Vulkan,
for example, you have to drop all Graphite images before their context.

**Panics in callbacks.** Skia calls Rust code in a few places, for example to read from a stream, to
load a resource, or to filter a paint. A panic can't unwind through C++, so it ends the process.

**The traits in `skia_safe::wrapper`.** They convert between the types of skia-safe and the pointers and
values of `skia-bindings`. With a wrong pointer, every safe function of the wrapper is wrong, too.

## Why the Rust API differs from C++

Each entry says what C++ allows, what Rust asks for instead, what went wrong without it, and what it
costs. Those that change how you write a program come first.

### Pixels that are borrowed from a canvas lock the canvas

In C++, `peekPixels()` returns a pointer into the canvas, and nothing stops you from drawing while you
use it. In Rust, the canvas is locked while the returned view exists:

```rust
let view = canvas.peek_pixels().unwrap();
canvas.clear(Color::RED); // panics
drop(view);
canvas.clear(Color::RED); // works
```

`Canvas::access_top_layer_pixels()`, `Surface::peek_pixels()`, and `Surface::peek_pixels_mut()` do the
same. The borrow checker can't help here, because a `Canvas` draws through `&self`, and the clones of a
`Surface` share one canvas.

- **Without it:** a draw changed a slice that Rust assumes to be constant. `restore()`, or a draw after
  `image_snapshot()`, even freed it.
- **Cost:** a check in each call. Measured on an Apple Silicon Mac in December 2026, this is 0.6 ns.
  Recording a rectangle into a picture takes 64 ns, and drawing one pixel takes 2.8 µs.

To keep pixels while you draw, copy them with `read_pixels()`.

### A surface that wraps your pixels can't be cloned

`SkSurfaces::WrapPixels()` returns an ordinary surface, and C++ relies on you to keep the memory alive.
In Rust, `surfaces::wrap_pixels()` returns a `WrappedSurface<'pixels>`. It has the methods of `Surface`,
but it can't be cloned or passed where a `Surface` is expected.

- **Without it:** a clone of the surface outlived the memory and drew into it.
- **Cost:** functions that should accept both kinds of surfaces need to take a `&Canvas`. If you
  can guarantee that the memory lives long enough, `unsafe { wrapped.release() }` returns a `Surface`.

### Writing into a bitmap can fail

In C++, the clones of a bitmap share their pixels, and each can write into them. In Rust, `erase()` and
its variants, `peek_pixels_mut()`, `read_pixels_to_bitmap()`, and `Canvas::from_bitmap()` return an error
if the pixels are shared, immutable, or missing:

```rust
let mut bitmap = Bitmap::new();
bitmap.alloc_n32_pixels((100, 100), None);
bitmap.erase_color(Color::WHITE)?;
let clone = bitmap.clone();
assert_eq!(bitmap.erase_color(Color::RED), Err(NotWritable::Shared));
```

- **Without it:** one clone changed the pixels while another one lent them out. After `as_image()`, this
  could even happen on another thread.
- **Cost:** a `Result` to handle. Write into the bitmap before you share it, or allocate a new one.

### Wrapping and extracting GPU textures is `unsafe`

This applies to the constructors of `BackendTexture` and `BackendRenderTarget`, to `get_backend_texture()`
and its relatives, to `adopt_texture_from()`, and to `delete_backend_texture()`. C++ describes the
requirements in comments.

- **Without it:** safe code could free a texture twice or draw into one that is gone.
- **Cost:** an `unsafe` block at the few places where a program connects Skia to a graphics API.

### Loading OpenGL functions is `unsafe`

`Interface::new_load_with()` and `new_load_with_cstr()` receive a function that returns addresses, and
Skia calls these addresses.

- **Without it:** `new_load_with(|_| 1 as _)` jumped to address 1 in safe code.
- **Cost:** an `unsafe` block. The common loaders, such as those of `glutin`, fulfill the requirements if
  the OpenGL context is current.

### Mapping a file into memory is `unsafe`

In C++, `SkData::MakeFromFileName()` maps the file into memory. In Rust, `Data::read_file()` reads it, and
`unsafe Data::from_mapped_file()` maps it. `Data::from_filename()` mapped the file in earlier versions. It
now reads the file and is deprecated, so that the compiler points out the change.

- **Without it:** another process that writes the file changed a slice that Rust assumes to be constant.
  If it shortened the file, the program crashed.
- **Cost:** a copy of the file in memory, or an `unsafe` block.

### SVG nodes return copies, and can't be changed while they are rendered

In C++, the getters of an SVG node return references. In Rust, they return copies, and the setters take
`&self`, because all handles to a node share it. A resource provider can't change nodes while an SVG is
rendered on its thread, not even those of another SVG. Doing so ends the process. The provider can still
render other SVGs.

- **Without it:** a change through one handle freed what another handle had lent out.
- **Cost:** a copy for each call of a getter. For lists, such as the points of a polygon, call the getter
  once before a loop. To loop over the children of a container without a copy, use `children_iter()`.

A `Text` has `append_child()`, but no `children()`, because Skia gives no access to them. An earlier
version of `children()` returned invalid nodes.

### Several types stay on their thread

`Animation`, `ParagraphBuilder`, `PixelRef`, `Shaper`, and `TopLayerPixels` are neither `Send` nor `Sync`.
In C++, the threads are up to you.

Only a `Surface` in main memory can still be moved to another thread, with `wrap_send()` while it has no
clones. For all other types, `wrap_send()` either changes nothing, because they are `Send` anyway, or it
doesn't exist. The callbacks of the asynchronous reads of a `Surface` have to be `Send`.

- **Without it:** these types share objects without synchronization, such as font managers and caches. An
  object without clones can share them, too. Sending an SVG container whose child was still in use crashed.
- **Cost:** create these objects on the thread that uses them. To move a GPU context together with all of
  its surfaces, see [Multithreading](skia-safe/README.md#multithreading).

### A deferred image is created from a stream, not from a `Codec`

In C++, `SkCodecs::DeferredImage()` takes a codec. In Rust, `codecs::deferred_image()` takes the stream,
which must be `Send` and `'static`. A `Codec` that only decodes accepts any stream.

- **Without it:** the image read from a stream that was gone, or on a thread that the stream doesn't
  support, because an image reads when it is drawn.
- **Cost:** you can't look at the codec before you create the image. For data in memory, use
  `images::deferred_from_encoded_data()`.

### Text has to be valid

In C++, text is a pointer, a length, and an encoding. In Rust, functions take an `EncodedText`, which is
implemented for `str`, `String`, `[char]`, and `[GlyphId]`. For UTF-16, use `Utf16Text::try_from()`, or
`unsafe as_utf16_unchecked()` if the text is known to be valid.

- **Without it:** safe code could implement `EncodedText` with any pointer, and Skia read beyond the end
  of incomplete text.
- **Cost:** none for the usual types. Text with more than 2³¹ − 1 bytes, characters, or glyphs panics,
  because Skia would write it into a buffer that is too small.

### Iterators and handlers of the shaper belong to one text

The run iterators and `TextBlobBuilderRunHandler` borrow the text they were created for.
`Shaper::shape_with_iterators()` panics if an iterator has another length than the text.
`FontRunIterator::current_font()` returns `None` before the first run.

- **Without it:** Skia read behind the end of the shorter text if the language iterator had the wrong
  length. With the other iterators, the result was wrong.
- **Cost:** a comparison of the lengths per call.

### A decode in several steps is an object of its own

In C++, `startScanlineDecode()` and `startIncrementalDecode()` change the codec, and you continue the
decode with other functions of the codec. In Rust, they return a `ScanlineDecode` or an
`IncrementalDecode`, which has these functions and borrows the codec, the `Options`, and the
destination of an incremental decode:

```rust
let mut decode = codec.start_scanline_decode(&info, &options)?;
decode.get_scanlines(&mut row, 1, row_bytes);
```

`Codec::get_yuva_planes()` needs a `&mut YUVAPixmaps`.

- **Without it:** Skia read `Options` and wrote into buffers that were already freed. After another decode
  was started in between, it wrote more than a row.
- **Cost:** keep the `Options` in a variable, and drop the decode before you use the codec again.

### A mesh buffer in main memory is updated only while nothing else holds it

`VertexBuffer::update()` and `IndexBuffer::update()` return `false` for a buffer in main memory that a
clone, a `Mesh`, or a `Picture` holds, too. In C++, they change it. Buffers on the GPU work as in C++.

- **Without it:** a `Picture` that recorded the mesh read the buffer on another thread while it changed.
- **Cost:** drop the `Mesh` before you update its buffer, or create a new buffer.

### Borrowed objects have lifetimes

`ParagraphCache<'a>`, `TextBlobIter<'a>`, `path::Iter<'a>`, and the `StructureElementNode<'a>` of PDF
documents borrow from the object they belong to. The infos that `Paragraph::visit()` and
`extended_visit()` pass to a closure are valid only during the call.

- **Without it:** each of them could outlive its owner.
- **Cost:** a struct that stores one needs a lifetime, and closures stored in a variable need to declare
  the type of the visitor info.

### Some functions return an `Option`

`PathIter::new()` and `PathContourIter::new()` return `None` if points or conic weights are missing, or
if a contour does not start with a move.
`Vertices::new_copy()` and `vertices::Builder::detach()` return `None` if an index refers to no vertex.

- **Without it:** `PathIter` read behind the end of the points, and a draw read behind the end of the
  vertices of a builder. `PathContourIter` ended the process, and `Vertices::new_copy()` used the last
  vertex for an invalid index.
- **Cost:** an `unwrap()`, if you know that the input is valid.

### Reading pixels accepts only pixel types

The generic functions that read pixels, and `DataTable::from_slice()`, need a type that implements the
`unsafe` trait `Pixel`, such as `u8`, `u32`, or `f32`.

- **Without it:** Skia could write any bytes into a `bool` or a reference, and padding could be read.
- **Cost:** implement `Pixel` for your own pixel types.

### Replaying a deferred Graphite canvas is `unsafe`

`InsertRecordingInfo::target_surface()` and `target_surface_with_state()` set the surface that a deferred
canvas replays into. Its texture must match the `TextureInfo` that the canvas was made with. C++ checks
this only in debug builds, and skia-safe can't read the `TextureInfo` of a surface.

- **Without it:** safe code could draw into a texture of another format, which is undefined behavior in
  Vulkan.
- **Cost:** an `unsafe` block for programs that use `Recorder::make_deferred_canvas()`.

### A Graphite recording belongs to its context

`Context::insert_recording()` returns `InsertStatus::InvalidRecording` for a recording or a target surface
of another context. `Context::read_pixels()` returns `false` for a surface of another context. C++ checks
this only in debug builds, or not at all.

- **Without it:** resources of one GPU device were used on another.
- **Cost:** a comparison per call.

### Too many clones end the process

Skia counts the handles of an object with 32 bits and doesn't check for an overflow. In our fork, a clone
aborts the process when there are 2³¹ handles, as `Arc` does.

- **Without it:** safe code that called `mem::forget()` on enough clones freed an object that was in use.
- **Cost:** a comparison per clone.

## How it is tested

[`tests/memory_safety.rs`](skia-safe/tests/memory_safety.rs),
[`tests/pixel_views.rs`](skia-safe/tests/pixel_views.rs), and
[`tests/send_sync.rs`](skia-safe/tests/send_sync.rs) contain a test for most of the entries above. The
first two also run under [Valgrind](https://valgrind.org) with `just test-valgrind`, which finds invalid
reads that don't change a result. [`tests/thread_safety.rs`](skia-safe/tests/thread_safety.rs) uses the
types that are `Send` or `Sync` from two threads, and `just test-tsan` runs it under
[ThreadSanitizer](https://clang.llvm.org/docs/ThreadSanitizer.html). None of them cover code that needs a
GPU.
