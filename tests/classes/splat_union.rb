class SplatUnion
  TABLE = []

  def self.go(args)
    a = [*args]
    a << :z
    p a
    TABLE[0] = [*args]
    TABLE[0] << nil
    p TABLE
  end
end
SplatUnion.go([:a, 1])
SplatUnion.go(:b)
SplatUnion.go(7)
