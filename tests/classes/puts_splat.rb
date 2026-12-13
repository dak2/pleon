class PutsSplat
  def self.go(a)
    puts [*a]
    take([*a])
  end

  def self.take(x)
    p x
  end
end
PutsSplat.go([1, :b])
PutsSplat.go([3, :c])
