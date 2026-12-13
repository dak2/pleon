class CvA
end

class CvB < CvA
end

x = 1
k = x > 0 ? CvA : 5
j = CvB
j = CvA
