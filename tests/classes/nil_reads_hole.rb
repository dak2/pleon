# Not CRuby's nil: where a `T` is needed, `first` and `last` raise like `fetch`.
class Holes
  def initialize
    @h = [nil] * 3
    @e = []
  end

  def first
    [@h.first]
  end

  def last
    [@h.last]
  end

  def none
    [@e.first]
  end

  def tail
    [@e.last]
  end

  # Nothing else here can raise, so this tests that `first` records the cause.
  def cause
    raise "outer"
  rescue RuntimeError
    @a = [@e.first]
  end

  def add
    @h.first + 1
  end
end

h = Holes.new
begin
  h.add
rescue NoMethodError => e
  p e.message
end
p :diverges
# Printed by nothing: CRuby raises none of these.
raised = 0
begin
  h.first
rescue TypeError => e
  raised += 1 if e.message == "element 0 is nil, which the element type cannot hold"
end
begin
  h.last
rescue TypeError => e
  raised += 1 if e.message == "element 2 is nil, which the element type cannot hold"
end
begin
  h.none
rescue IndexError => e
  raised += 1 if e.message == "index 0 outside of array bounds: 0...0"
end
begin
  h.tail
rescue IndexError => e
  raised += 1 if e.message == "index -1 outside of array bounds: 0...0"
end
begin
  h.cause
rescue IndexError => e
  raised += 1 if e.cause.message == "outer"
end
h.first if raised == 5
