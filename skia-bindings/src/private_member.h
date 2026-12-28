#ifndef SKIA_BINDINGS_PRIVATE_MEMBER_H
#define SKIA_BINDINGS_PRIVATE_MEMBER_H

// Unnamed like the namespace of the tags, so that the friend function below is the one that a tag
// declares.
namespace {

// Reads a private member of a Skia class without patching Skia.
//
// C++ does not check access for names used in an explicit template instantiation
// ([temp.explicit]), so `template struct PrivateMember<Tag, &Class::fPrivate>;` may name a private
// member. The instantiation defines the friend function `memberPointer(Tag)`, which returns the
// pointer to that member, and code outside the class reaches it through the tag. A renamed member
// or a changed member type fails to compile here.
template <typename Tag, typename Tag::Type Member>
struct PrivateMember {
    friend typename Tag::Type memberPointer(Tag) { return Member; }
};

}  // namespace

#endif //SKIA_BINDINGS_PRIVATE_MEMBER_H
