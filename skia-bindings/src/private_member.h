#ifndef SKIA_BINDINGS_PRIVATE_MEMBER_H
#define SKIA_BINDINGS_PRIVATE_MEMBER_H

// Unnamed like the namespace of the tags, so that the friend function below is the one that a tag
// declares.
namespace {

// Reads a private member of a Skia class, so that Skia doesn't need a patch that makes it public.
//
// `template struct PrivateMember<Tag, &Class::fPrivate>;` makes `memberPointer(Tag())` return the
// pointer to that member. C++ allows private names only in such an instantiation ([temp.explicit]).
template <typename Tag, typename Tag::Type Member>
struct PrivateMember {
    friend typename Tag::Type memberPointer(Tag) { return Member; }
};

}  // namespace

#endif //SKIA_BINDINGS_PRIVATE_MEMBER_H
