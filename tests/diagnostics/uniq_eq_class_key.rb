class Loose
  def ==(other)
    true
  end
end
class UniqLoose
  def self.go(xs)
    p xs.uniq { |x| x }
  end
end
UniqLoose.go([Loose.new, Loose.new])
