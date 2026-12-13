class FreezeWanted
  OPT = { a: 1, b: "x" }.freeze

  def self.optional
    { a: 1 }.freeze
  end

  def self.size_of(h)
    h.size
  end

  def self.show(h)
    p h
    p h.frozen?
  end

  def self.same(x)
    x
  end

  def self.named(x:)
    x
  end

  def self.keyword(h:)
    show(h)
  end
end

p FreezeWanted::OPT
p FreezeWanted.optional
p FreezeWanted.size_of({ a: 1 }.freeze)
FreezeWanted.show({ a: 1 }.freeze)
FreezeWanted.show({}.freeze)
FreezeWanted.keyword(h: { a: 2 }.freeze)
p({ a: 3 }.freeze)
p({ a: 4 }.freeze, { a: 5 }.freeze)
p FreezeWanted.same({ a: 6 }.freeze)
p FreezeWanted.named(x: { a: 7 }.freeze)
