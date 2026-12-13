class TupleRetype
  def self.go(i)
    t = [1, :a]
    t[i] = 2
    p t
    u = [1, :a]
    u[0] = :b
    p u
  end
end
TupleRetype.go(0)
TupleRetype.go(1)
