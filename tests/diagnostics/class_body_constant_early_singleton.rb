class CbeFirst
  p CbeSecond.at(0)
end

class CbeSecond
  T = [5, 6]
  def self.at(i) = T[i]
end
