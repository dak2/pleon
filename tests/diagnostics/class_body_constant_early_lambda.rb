early = -> { CbeLate.new.at(0) }
early.call

class CbeLate
  T = [5, 6]
  def at(i) = T[i]
end
