class UniqKeys
  def self.go(xs)
    p xs.uniq { |x| x }
  end
end
UniqKeys.go([1, 1.0, 2])
