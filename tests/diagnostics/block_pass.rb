def undeclared_block(&blk)
  blk.call
end

def ints_only(&blk)
  ["a"].each(&blk)
end

def wants_int
  yield 1
end

f = ->(x) { x.to_s } #: ^(Integer) -> String
n = 1
[1].each(&n)
{ a: 1 }.each(&f)
[1].each_with_index(&:to_s)
g = -> { 1 }
[1].each(&g)
wants_int(&f)
maybe = [1, nil] #: Array[Integer?]
maybe.each(&:to_s)
one = ->(x) { x } #: ^(Integer) -> Integer
{ a: 1 }.each(&one)

# Names the defs above, so their errors stay errors.
[:ints_only, :undeclared_block].size
